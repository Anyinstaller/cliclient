use anyhow::{bail, Context, Result};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ,
    GENERIC_WRITE, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    OPEN_EXISTING, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Pipes::WaitNamedPipeW;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use crate::args::{pipe_path, CONNECT_TIMEOUT_MS};

pub enum ReadOutcome {
    Data(usize),
    Timeout,
    Closed,
}

pub struct PipeConnection {
    handle: HANDLE,
}

// Windows named pipe handles support one pending read and one pending write at
// the same time. The reader thread and UI thread use separate operations.
unsafe impl Send for PipeConnection {}
unsafe impl Sync for PipeConnection {}

impl PipeConnection {
    pub fn connect(name: &str) -> Result<Self> {
        let path = pipe_path(name)?;
        let wide = wide_str(&path);
        let available = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), CONNECT_TIMEOUT_MS) };
        if !available.as_bool() {
            return Err(windows::core::Error::from_thread())
                .with_context(|| format!("failed to connect to {path}"));
        }
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL
                    | FILE_FLAG_OVERLAPPED
                    | SECURITY_SQOS_PRESENT
                    | SECURITY_IDENTIFICATION,
                None,
            )
        }
        .with_context(|| format!("failed to open AIP pipe {path}"))?;
        Ok(Self { handle })
    }

    pub fn read_some(&self, buffer: &mut [u8], timeout: Duration) -> Result<ReadOutcome> {
        let event = OwnedEvent::new()?;
        let mut overlapped = OVERLAPPED {
            hEvent: event.0,
            ..Default::default()
        };
        let result = unsafe { ReadFile(self.handle, Some(buffer), None, Some(&mut overlapped)) };
        let transferred = match result {
            Ok(()) => {
                completed_bytes(self.handle, &overlapped).context("GetOverlappedResult failed")?
            }
            Err(error) if is_win32(&error, ERROR_IO_PENDING) => {
                if !wait(event.0, timeout)? {
                    cancel_and_reap(self.handle, &overlapped);
                    return Ok(ReadOutcome::Timeout);
                }
                match completed_bytes(self.handle, &overlapped) {
                    Ok(count) => count,
                    Err(error) if is_pipe_closed(&error) => return Ok(ReadOutcome::Closed),
                    Err(error) => return Err(error).context("GetOverlappedResult failed"),
                }
            }
            Err(error) if is_pipe_closed(&error) => return Ok(ReadOutcome::Closed),
            Err(error) => return Err(error).context("ReadFile failed"),
        };
        if transferred == 0 {
            Ok(ReadOutcome::Closed)
        } else {
            Ok(ReadOutcome::Data(transferred))
        }
    }

    pub fn write_all(&self, bytes: &[u8], timeout: Duration) -> Result<()> {
        let deadline = std::time::Instant::now() + timeout;
        let mut offset = 0usize;
        while offset < bytes.len() {
            let event = OwnedEvent::new()?;
            let mut overlapped = OVERLAPPED {
                hEvent: event.0,
                ..Default::default()
            };
            let result = unsafe {
                WriteFile(
                    self.handle,
                    Some(&bytes[offset..]),
                    None,
                    Some(&mut overlapped),
                )
            };
            let transferred = match result {
                Ok(()) => completed_bytes(self.handle, &overlapped)
                    .context("GetOverlappedResult failed")?,
                Err(error) if is_win32(&error, ERROR_IO_PENDING) => {
                    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                    if remaining.is_zero() || !wait(event.0, remaining)? {
                        cancel_and_reap(self.handle, &overlapped);
                        bail!("AIP pipe write timed out");
                    }
                    completed_bytes(self.handle, &overlapped)
                        .context("GetOverlappedResult failed")?
                }
                Err(error) => return Err(error).context("WriteFile failed"),
            };
            if transferred == 0 {
                bail!("AIP pipe write made no progress");
            }
            offset += transferred;
        }
        Ok(())
    }
}

impl Drop for PipeConnection {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

struct OwnedEvent(HANDLE);

impl OwnedEvent {
    fn new() -> Result<Self> {
        let handle = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
            .context("CreateEventW failed")?;
        Ok(Self(handle))
    }
}

impl Drop for OwnedEvent {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn wait(event: HANDLE, timeout: Duration) -> Result<bool> {
    let millis = timeout.as_millis().min(u32::MAX as u128) as u32;
    match unsafe { WaitForSingleObject(event, millis) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(windows::core::Error::from_thread()).context("WaitForSingleObject failed"),
    }
}

fn completed_bytes(handle: HANDLE, overlapped: &OVERLAPPED) -> windows::core::Result<usize> {
    let mut transferred = 0u32;
    unsafe { GetOverlappedResult(handle, overlapped, &mut transferred, false) }?;
    Ok(transferred as usize)
}

fn cancel_and_reap(handle: HANDLE, overlapped: &OVERLAPPED) {
    unsafe {
        let _ = CancelIoEx(handle, Some(overlapped));
        let mut transferred = 0u32;
        let _ = GetOverlappedResult(handle, overlapped, &mut transferred, true);
    }
}

fn is_pipe_closed(error: &windows::core::Error) -> bool {
    is_win32(error, ERROR_BROKEN_PIPE) || is_win32(error, ERROR_PIPE_NOT_CONNECTED)
}

fn is_win32(error: &windows::core::Error, code: windows::Win32::Foundation::WIN32_ERROR) -> bool {
    (error.code().0 as u32 & 0xFFFF) == code.0
}

fn wide_str(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
