pub mod auth;
pub mod config;
pub mod debugger;
pub mod errors;
pub mod events;
pub mod ipc;
pub mod plugin;
pub mod process;
pub mod profiler;
pub mod project;
pub mod runtime;
pub mod scanner;
pub mod script;
pub mod workflow;

pub use errors::{PyHornetError, Result};

/// Windows `CREATE_NO_WINDOW` process creation flag (`0x08000000`).
/// Prevents GUI applications (`windows_subsystem = "windows"`) from flashing transient
/// console windows when spawning helper processes such as `py`, `where.exe`, `python.exe`,
/// `cmd.exe`, or `powershell.exe`.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Create a [`std::process::Command`] configured to run without spawning a visible console window
/// on Windows.
pub fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}
