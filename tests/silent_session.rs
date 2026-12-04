#![cfg(windows)]

use anyhow::{bail, Context, Result};
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::FromRawHandle;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use wait_timeout::ChildExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};

use cliclient::{Frame, FrameDecoder};

const CONFIG: &str = r#"
protocol = 1
name = "CLI Demo"
version = "1.0.0"

[defaults]
installLocation = '%LocalAppData%\Programs\CLI Demo'
createStartMenuFolder = true
createDesktopShortcut = true
"#;

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Server {
    handle: HANDLE,
}

impl Server {
    fn create(name: &str) -> Result<Self> {
        let path = format!(r"\\.\pipe\{name}");
        let wide = wide(&path);
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(PIPE_ACCESS_DUPLEX.0),
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                1024 * 1024,
                1024 * 1024,
                0,
                None,
            )
        };
        if handle.is_invalid() {
            return Err(windows::core::Error::from_thread()).context("CreateNamedPipeW failed");
        }
        Ok(Self { handle })
    }

    fn connect(&self) -> Result<()> {
        match unsafe { ConnectNamedPipe(self.handle, None) } {
            Ok(()) => Ok(()),
            Err(error) if error.code().0 as u32 == ERROR_PIPE_CONNECTED.0 => Ok(()),
            Err(error) => Err(error).context("ConnectNamedPipe failed"),
        }
    }

    fn into_file(self) -> File {
        let handle = self.handle;
        std::mem::forget(self);
        unsafe { File::from_raw_handle(handle.0) }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

#[test]
fn silent_cli_session_completes_aip_handshake() -> Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("config.toml"), CONFIG)?;
    let pipe_name = unique_pipe_name();
    let server = Server::create(&pipe_name)?;

    let mut child = ChildGuard(
        Command::new(env!("CARGO_BIN_EXE_cliclient"))
            .current_dir(dir.path())
            .arg("--aip-pipe-name")
            .arg(&pipe_name)
            .arg("--silent")
            .arg("--no-pause")
            .arg("--no-color")
            .arg("--language")
            .arg("en-US")
            .arg("--install-location")
            .arg(r"D:\Apps\CLI Demo")
            .arg("--no-start-menu-folder")
            .arg("--no-desktop-shortcut")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("failed to spawn cliclient")?,
    );

    server.connect()?;
    let mut pipe = server.into_file();

    let location = read_frame(&mut pipe, "location")?;
    assert_eq!(location.message_type, "setInstallLocation");
    assert_eq!(
        location.document.get("value").and_then(toml::Value::as_str),
        Some(r"D:\Apps\CLI Demo")
    );
    let start_menu = read_frame(&mut pipe, "start-menu")?;
    assert_eq!(start_menu.message_type, "setCreateStartMenuFolder");
    assert_eq!(
        start_menu
            .document
            .get("value")
            .and_then(toml::Value::as_bool),
        Some(false)
    );
    let desktop = read_frame(&mut pipe, "desktop")?;
    assert_eq!(desktop.message_type, "setCreateDesktopShortcut");
    assert_eq!(
        desktop.document.get("value").and_then(toml::Value::as_bool),
        Some(false)
    );
    let start = read_frame(&mut pipe, "start")?;
    assert_eq!(start.message_type, "startInstall");

    write_frame(
        &mut pipe,
        "type = \"installProgress\"\nstage = \"extracting\"\npercent = 42\ncurrent = 5\ntotal = 10",
    )
    .context("write extracting progress")?;
    write_frame(
        &mut pipe,
        "type = \"installProgress\"\nstage = \"finishing\"\npercent = 100",
    )
    .context("write finishing progress")?;
    write_frame(&mut pipe, "type = \"installFinished\"\nsuccess = true")
        .context("write finished message")?;

    let ready = read_frame(&mut pipe, "ready").context("read readyToExit")?;
    assert_eq!(ready.message_type, "readyToExit");

    let (status, stdout, stderr) = finish_child(&mut child)?;
    assert!(status.success(), "cliclient failed: {stderr}");
    assert!(
        stdout.contains("[ 42%] Extracting files"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("Installation complete"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn interactive_cli_queries_state_and_uses_defaults() -> Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("config.toml"), CONFIG)?;
    let pipe_name = unique_pipe_name();
    let server = Server::create(&pipe_name)?;

    let mut child = ChildGuard(
        Command::new(env!("CARGO_BIN_EXE_cliclient"))
            .current_dir(dir.path())
            .arg("--aip-pipe-name")
            .arg(&pipe_name)
            .arg("--no-pause")
            .arg("--no-color")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("failed to spawn interactive cliclient")?,
    );
    {
        let mut stdin = child.0.stdin.take().context("missing stdin")?;
        stdin.write_all(b"2\n\n\n\n\n")?;
        stdin.flush()?;
    }

    server.connect()?;
    let mut pipe = server.into_file();

    assert_eq!(
        read_frame(&mut pipe, "location")?.message_type,
        "setInstallLocation"
    );
    assert_eq!(
        read_frame(&mut pipe, "start-menu")?.message_type,
        "setCreateStartMenuFolder"
    );
    assert_eq!(
        read_frame(&mut pipe, "desktop")?.message_type,
        "setCreateDesktopShortcut"
    );
    assert_eq!(
        read_frame(&mut pipe, "query")?.message_type,
        "queryInstallState"
    );
    write_frame(
        &mut pipe,
        "type = \"installState\"\nvalid = true\ninstalled = false\noperation = \"install\"\nallowed = true\nversion = \"1.0.0\"",
    )?;
    assert_eq!(read_frame(&mut pipe, "start")?.message_type, "startInstall");
    write_frame(
        &mut pipe,
        "type = \"installProgress\"\nstage = \"validating\"\npercent = 0",
    )?;
    write_frame(
        &mut pipe,
        "type = \"installProgress\"\nstage = \"finishing\"\npercent = 100",
    )?;
    write_frame(&mut pipe, "type = \"installFinished\"\nsuccess = true")?;
    assert_eq!(read_frame(&mut pipe, "ready")?.message_type, "readyToExit");

    let (status, stdout, stderr) = finish_child(&mut child)?;
    assert!(status.success(), "interactive cliclient failed: {stderr}");
    assert!(stdout.contains("Installation state"), "stdout: {stdout}");
    assert!(stdout.contains("Installation complete"), "stdout: {stdout}");
    Ok(())
}

fn finish_child(child: &mut ChildGuard) -> Result<(std::process::ExitStatus, String, String)> {
    let status = child
        .0
        .wait_timeout(Duration::from_secs(10))?
        .context("cliclient did not exit")?;
    let mut stdout = String::new();
    child
        .0
        .stdout
        .take()
        .context("missing stdout")?
        .read_to_string(&mut stdout)?;
    let mut stderr = String::new();
    child
        .0
        .stderr
        .take()
        .context("missing stderr")?
        .read_to_string(&mut stderr)?;
    Ok((status, stdout, stderr))
}

fn read_frame(pipe: &mut File, label: &str) -> Result<Frame> {
    let mut header = [0u8; 4];
    pipe.read_exact(&mut header)
        .context("failed to read frame header")?;
    let length = u32::from_le_bytes(header) as usize;
    if length == 0 || length > 1024 * 1024 {
        bail!("invalid frame length for {label}: {length}");
    }
    let mut framed = Vec::with_capacity(4 + length);
    framed.extend_from_slice(&header);
    framed.resize(4 + length, 0);
    pipe.read_exact(&mut framed[4..])
        .context("failed to read frame body")?;
    FrameDecoder::new()
        .push(&framed)?
        .into_iter()
        .next()
        .context("frame body produced no message")
}

fn write_frame(pipe: &mut File, body: &str) -> Result<()> {
    pipe.write_all(&(body.len() as u32).to_le_bytes())?;
    pipe.write_all(body.as_bytes())?;
    pipe.flush()?;
    Ok(())
}

fn unique_pipe_name() -> String {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("aip-{:016x}{:016x}-client", std::process::id(), stamp)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
