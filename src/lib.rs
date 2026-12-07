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

use anyhow::{Context, Result};

pub fn run() -> Result<u8> {
    harden_dll_search()?;
    session::run()
}

fn harden_dll_search() -> Result<()> {
    use windows::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };

    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .context("SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) failed")
}
