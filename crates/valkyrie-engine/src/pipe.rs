//! A named pipe for this computer only. Programs run by the same user can talk to a running
//! session through it.

#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::os::windows::io::FromRawHandle;
use valkyrie_core::{Error, Result};
use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

/// The first instance fails when the name is taken, so two sessions cannot share it.
const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;

fn path(name: &str) -> Result<String> {
    let fine = !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !fine {
        let fix = "use up to 64 letters, digits and dashes";
        return Err(Error::new("engine.bad_pipe_name", format!("`{name}` is not a session name"), fix));
    }
    Ok(format!(r"\\.\pipe\valkyrie-{name}"))
}

/// The serving end.
///
/// ```no_run
/// use std::io::Write;
/// use valkyrie_engine::pipe::Listener;
///
/// let mut listener = Listener::bind("demo")?;
/// let mut client = listener.accept()?;
/// client.write_all(b"hello\n").unwrap();
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Listener {
    path: Vec<u16>,
    name: String,
    waiting: Option<File>,
}

impl Listener {
    /// Takes the name. An error when another session has it.
    pub fn bind(name: &str) -> Result<Self> {
        let path: Vec<u16> = path(name)?.encode_utf16().chain([0]).collect();
        let mut listener = Listener { path, name: name.to_string(), waiting: None };
        listener.waiting = Some(listener.instance(FILE_FLAG_FIRST_PIPE_INSTANCE)?);
        Ok(listener)
    }

    fn instance(&self, flags: u32) -> Result<File> {
        // SAFETY: the path is a NUL-terminated UTF-16 string that lives across the call, and a
        // null security attributes pointer asks for the default, which gives others read
        // access only.
        let handle = unsafe {
            CreateNamedPipeW(
                self.path.as_ptr(),
                PIPE_ACCESS_DUPLEX | flags,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                std::ptr::null(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            let fix = "choose another name, or stop the session that has it";
            let message = format!("the session name `{}` cannot be used", self.name);
            return Err(Error::new("engine.pipe_taken", message, fix));
        }
        // SAFETY: the handle is valid and owned by nobody else; the File closes it.
        Ok(unsafe { File::from_raw_handle(handle.cast()) })
    }

    /// Waits for the next program to connect.
    pub fn accept(&mut self) -> Result<File> {
        use std::os::windows::io::AsRawHandle;
        let pipe = match self.waiting.take() {
            Some(pipe) => pipe,
            None => self.instance(0)?,
        };
        // SAFETY: the handle belongs to `pipe`, which lives across the call; no overlapped
        // structure is given, so the call blocks until a client is there.
        let connected = unsafe { ConnectNamedPipe(pipe.as_raw_handle().cast(), std::ptr::null_mut()) };
        // SAFETY: reading the last error of this thread has no preconditions.
        if connected == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
            let fix = "try again";
            return Err(Error::new("engine.pipe_failed", "a connection could not be taken", fix));
        }
        self.waiting = self.instance(0).ok();
        Ok(pipe)
    }
}

/// Connects to a running session.
pub fn connect(name: &str) -> Result<File> {
    let path = path(name)?;
    for _ in 0..50 {
        match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(file) => return Ok(file),
            // 231: every instance is busy for a moment.
            Err(e) if e.raw_os_error() == Some(231) => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(_) => break,
        }
    }
    let fix = "start it with `valk serve`, and use the same name";
    Err(Error::new("engine.no_session", format!("no session `{name}` is running"), fix))
}
