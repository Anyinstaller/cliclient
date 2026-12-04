use anyhow::{bail, Result};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::args::Arguments;
use crate::config::ClientConfig;
use crate::frame::{Frame, FrameDecoder};
use crate::i18n::Language;
use crate::messages::{self, Finished, InstallState};
use crate::pipe::{PipeConnection, ReadOutcome};
use crate::ui::Ui;

const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const QUERY_TIMEOUT: Duration = Duration::from_millis(800);
const READ_POLL_TIMEOUT: Duration = Duration::from_millis(200);

pub enum BackendEvent {
    Frame(Frame),
    Closed,
    Error(String),
}

pub struct BackendSession {
    pipe: Arc<PipeConnection>,
    receiver: Receiver<BackendEvent>,
}

impl BackendSession {
    pub fn connect(pipe_name: &str) -> Result<Self> {
        let pipe = Arc::new(PipeConnection::connect(pipe_name)?);
        let (sender, receiver) = mpsc::channel();
        let reader_pipe = Arc::clone(&pipe);
        std::thread::spawn(move || read_frames(reader_pipe, sender));
        Ok(Self { pipe, receiver })
    }

    pub fn send(&self, bytes: &[u8]) -> Result<()> {
        self.pipe.write_all(bytes, WRITE_TIMEOUT)
    }

    pub fn try_recv(&self) -> Option<BackendEvent> {
        self.receiver.try_recv().ok()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Option<BackendEvent>> {
        match self.receiver.recv_timeout(timeout) {
            Ok(event) => Ok(Some(event)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                bail!("AIP backend reader stopped unexpectedly")
            }
        }
    }
}

pub fn run() -> Result<u8> {
    let arguments = Arguments::parse()?;
    let system_language = arguments.language.unwrap_or_else(Language::system_default);
    if arguments.help {
        print!("{}", crate::args::help_text(system_language));
        return Ok(0);
    }
    if arguments.version {
        println!("cliclient {}", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }

    let config = ClientConfig::read(Path::new("config.toml"))?;
    let pipe_name = arguments.require_pipe_name()?.to_owned();
    let session = BackendSession::connect(&pipe_name)?;
    let interactive = !arguments.silent;
    let mut ui = Ui::new(
        system_language,
        !arguments.no_color,
        interactive,
        arguments.no_pause,
    );
    if interactive && arguments.language.is_none() {
        ui.choose_language(system_language)?;
    }
    ui.heading(&config);

    let location = match arguments.install_location {
        Some(location) => location,
        None if interactive => ui.prompt_location(&config.defaults.install_location)?,
        None => config.defaults.install_location.clone(),
    };
    validate_location(&location)?;

    let start_menu = match arguments.start_menu_folder {
        Some(value) => value,
        None if interactive => {
            ui.prompt_start_menu_folder(config.defaults.create_start_menu_folder)?
        }
        None => config.defaults.create_start_menu_folder,
    };
    let desktop = match arguments.desktop_shortcut {
        Some(value) => value,
        None if interactive => {
            ui.prompt_desktop_shortcut(config.defaults.create_desktop_shortcut)?
        }
        None => config.defaults.create_desktop_shortcut,
    };

    session.send(&messages::settings_frames(&location, start_menu, desktop)?)?;
    if interactive {
        if let Some(state) = query_install_state(&session, &location, QUERY_TIMEOUT)? {
            ui.show_install_state(&state);
            if !state.allowed {
                send_ready_to_exit(&session);
                return Ok(1);
            }
        }
    }
    ui.show_settings(&location, start_menu, desktop);
    if !ui.confirm_install()? {
        send_ready_to_exit(&session);
        return Ok(0);
    }

    session.send(&messages::start_install_frame()?)?;
    let finished = wait_for_install(&session, &mut ui)?;
    ui.show_finished(&finished, &location);
    ui.pause_before_exit()?;
    send_ready_to_exit(&session);
    Ok(if finished.success { 0 } else { 1 })
}

fn wait_for_install(session: &BackendSession, ui: &mut Ui) -> Result<Finished> {
    loop {
        let Some(event) = session.recv_timeout(Duration::from_secs(1))? else {
            continue;
        };
        match event {
            BackendEvent::Frame(frame) => match frame.message_type.as_str() {
                "installProgress" => {
                    if let Some(progress) = messages::parse_progress(&frame.document) {
                        ui.progress(&progress);
                    }
                }
                "installFinished" => {
                    ui.finish_progress_line();
                    return messages::parse_finished(&frame.document);
                }
                "installState" => {
                    if let Some(state) = messages::parse_install_state(&frame.document) {
                        ui.show_install_state(&state);
                    }
                }
                _ => {}
            },
            BackendEvent::Closed => {
                ui.finish_progress_line();
                bail!("the installer service disconnected before installation finished");
            }
            BackendEvent::Error(message) => {
                ui.finish_progress_line();
                bail!("AIP pipe error: {message}");
            }
        }
    }
}

fn query_install_state(
    session: &BackendSession,
    location: &str,
    timeout: Duration,
) -> Result<Option<InstallState>> {
    session.send(&messages::query_state_frame(location)?)?;
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        let Some(event) = session.recv_timeout(remaining.min(Duration::from_millis(100)))? else {
            continue;
        };
        match event {
            BackendEvent::Frame(frame) => match frame.message_type.as_str() {
                "installState" => return Ok(messages::parse_install_state(&frame.document)),
                "installFinished" => {
                    bail!("backend finished before installation started")
                }
                _ => {}
            },
            BackendEvent::Closed => bail!("installer service disconnected"),
            BackendEvent::Error(message) => bail!("AIP pipe error: {message}"),
        }
    }
}
fn read_frames(pipe: Arc<PipeConnection>, sender: Sender<BackendEvent>) {
    let mut decoder = FrameDecoder::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        match pipe.read_some(&mut buffer, READ_POLL_TIMEOUT) {
            Ok(ReadOutcome::Data(count)) => match decoder.push(&buffer[..count]) {
                Ok(frames) => {
                    for frame in frames {
                        if sender.send(BackendEvent::Frame(frame)).is_err() {
                            return;
                        }
                    }
                }
                Err(error) => {
                    let _ = sender.send(BackendEvent::Error(format!("{error:#}")));
                    return;
                }
            },
            Ok(ReadOutcome::Timeout) => continue,
            Ok(ReadOutcome::Closed) => {
                let _ = sender.send(BackendEvent::Closed);
                return;
            }
            Err(error) => {
                let _ = sender.send(BackendEvent::Error(format!("{error:#}")));
                return;
            }
        }
    }
}

fn validate_location(location: &str) -> Result<()> {
    let trimmed = location.trim();
    if trimmed.is_empty() {
        bail!("install location cannot be empty");
    }
    if trimmed.encode_utf16().count() > 32_767 {
        bail!("install location is too long");
    }
    Ok(())
}

fn send_ready_to_exit(session: &BackendSession) {
    if let Ok(frame) = messages::ready_to_exit_frame() {
        let _ = session.send(&frame);
    }
}
