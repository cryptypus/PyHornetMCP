//! Windows Desktop and Start Menu `.lnk` shortcut creation and cleanup.

use std::fs;
use std::path::{Path, PathBuf};

use pyhornet_core::{hidden_command, PyHornetError, Result};

use crate::path_env::InstallScope;

/// Escape a string for inclusion inside a single-quoted PowerShell literal.
fn ps_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Create a Windows `.lnk` shortcut via `WScript.Shell` COM automation.
/// Properly handles paths with spaces and custom `.ico` icons.
pub fn create_shortcut(
    lnk_path: &Path,
    target_path: &Path,
    arguments: &str,
    working_dir: &Path,
    icon_path: &Path,
    description: &str,
) -> Result<()> {
    if let Some(parent) = lnk_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $sc = $ws.CreateShortcut({lnk}); \
         $sc.TargetPath = {tgt}; \
         $sc.Arguments = {args}; \
         $sc.WorkingDirectory = {wd}; \
         $sc.IconLocation = {ico}; \
         $sc.Description = {desc}; \
         $sc.Save()",
        lnk = ps_single_quote(&lnk_path.to_string_lossy()),
        tgt = ps_single_quote(&target_path.to_string_lossy()),
        args = ps_single_quote(arguments),
        wd = ps_single_quote(&working_dir.to_string_lossy()),
        ico = ps_single_quote(&format!("{},0", icon_path.display())),
        desc = ps_single_quote(description),
    );

    let out = hidden_command("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .output()
        .map_err(|e| PyHornetError::Runtime(format!("failed to invoke PowerShell for shortcut: {e}")))?;

    if !out.status.success() {
        return Err(PyHornetError::Runtime(format!(
            "failed to create shortcut '{}': {}",
            lnk_path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

pub fn desktop_dir(scope: InstallScope) -> Option<PathBuf> {
    match scope {
        InstallScope::Machine => std::env::var("PUBLIC")
            .ok()
            .map(|p| PathBuf::from(p).join("Desktop"))
            .or_else(dirs::desktop_dir),
        InstallScope::User => dirs::desktop_dir(),
    }
}

pub fn start_menu_programs_dir(scope: InstallScope) -> Option<PathBuf> {
    match scope {
        InstallScope::Machine => std::env::var("ProgramData")
            .ok()
            .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs")),
        InstallScope::User => std::env::var("APPDATA")
            .ok()
            .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs")),
    }
}
