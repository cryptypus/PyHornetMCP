pub mod engine;
pub mod path_env;
pub mod registry;
pub mod shortcuts;

use std::path::Path;

use pyhornet_core::config::default_workspace_dir;
use pyhornet_core::hidden_command;
use pyhornet_core::runtime::PythonRuntimeInfo;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirstLaunchReport {
    pub windows_version: String,
    pub architecture: String,
    pub discovered_runtimes: Vec<PythonRuntimeInfo>,
    pub webview2_detected: bool,
    pub default_workspace_dir: String,
    pub managed_debugging_note: String,
}

/// Run PyHornet's non-intrusive first-launch environment inspection.
/// Never installs system packages or alters PATH.
pub fn inspect_first_launch() -> FirstLaunchReport {
    let windows_version = detect_windows_version();
    let discovered_runtimes = pyhornet_runtime::discover_runtimes(&[]);
    let webview2_detected = detect_webview2_runtime();

    FirstLaunchReport {
        windows_version,
        architecture: std::env::consts::ARCH.to_string(),
        discovered_runtimes,
        webview2_detected,
        default_workspace_dir: default_workspace_dir().to_string_lossy().into_owned(),
        managed_debugging_note: "PyHornet debugs applications through its opt-in managed launcher using debugpy when installed or PyHornet's built-in pure-stdlib DAP adapter. System Python installations are never modified automatically.".to_string(),
    }
}

fn detect_windows_version() -> String {
    if let Ok(out) = hidden_command("cmd").args(["/C", "ver"]).output()
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !text.is_empty() {
            return text;
        }
    }
    "Windows".to_string()
}

fn detect_webview2_runtime() -> bool {
    let candidates = [
        r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application",
        r"C:\Program Files\Microsoft\EdgeWebView\Application",
    ];
    candidates.iter().any(|p| Path::new(p).is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_first_launch_report() {
        let report = inspect_first_launch();
        assert!(!report.windows_version.is_empty());
        assert!(!report.default_workspace_dir.is_empty());
    }
}
