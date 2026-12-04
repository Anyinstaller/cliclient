#![cfg(windows)]

mod args;
mod config;
mod frame;
mod i18n;
mod messages;
mod pipe;
mod session;
mod ui;

pub use args::Arguments;
pub use config::ClientConfig;
pub use frame::{Frame, FrameDecoder};
pub use i18n::Language;
pub use messages::{Finished, InstallState, Operation, Progress};
pub use session::{BackendEvent, BackendSession};
pub use ui::sanitize_terminal_text;

use anyhow::Result;

pub fn run() -> Result<u8> {
    session::run()
}
