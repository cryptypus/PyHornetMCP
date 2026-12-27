//! Safe Windows `PATH` environment variable manipulation.
//!
//! Preserves all existing PATH entries verbatim, avoids duplicate entries across
//! upgrades/reinstalls, points strictly to the CLI executable directory (`<InstallDir>\cli`),
//! and removes only the exact entry added by PyHornet during uninstallation.

use std::ptr;

use pyhornet_core::{PyHornetError, Result};
use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallScope {
    User,
    Machine,
}

impl InstallScope {
    pub fn env_key(self) -> (HKEY, &'static str) {
        match self {
            InstallScope::User => (HKEY_CURRENT_USER, "Environment"),
            InstallScope::Machine => (
                HKEY_LOCAL_MACHINE,
                r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            ),
        }
    }
}

/// Normalize a Windows directory path for duplicate comparison (case-insensitive, strip trailing `\`).
fn normalize_path_entry(entry: &str) -> String {
    let trimmed = entry.trim().trim_matches('"');
    let without_trailing = trimmed.trim_end_matches(['\\', '/']);
    without_trailing.to_ascii_lowercase()
}

/// Pure function: append `cli_dir` to an existing Windows `PATH` string without overwriting
/// existing entries or creating duplicates. Returns `(new_path, changed)`.
pub fn add_path_entry(existing: &str, cli_dir: &str) -> (String, bool) {
    let target = cli_dir.trim().trim_end_matches(['\\', '/']);
    if target.is_empty() {
        return (existing.to_string(), false);
    }
    let target_norm = normalize_path_entry(target);

    let entries: Vec<&str> = existing
        .split(';')
        .filter(|s| !s.trim().is_empty())
        .collect();

    if entries
        .iter()
        .any(|e| normalize_path_entry(e) == target_norm)
    {
        return (existing.to_string(), false);
    }

    if existing.trim().is_empty() {
        return (target.to_string(), true);
    }

    let trimmed_end = existing.trim_end_matches(';');
    (format!("{trimmed_end};{target}"), true)
}

/// Pure function: remove ONLY entries matching `cli_dir` from `existing`, preserving all other
/// entries in their original order. Returns `(new_path, changed)`.
pub fn remove_path_entry(existing: &str, cli_dir: &str) -> (String, bool) {
    let target_norm = normalize_path_entry(cli_dir);
    if target_norm.is_empty() || existing.is_empty() {
        return (existing.to_string(), false);
    }

    let mut kept: Vec<&str> = Vec::new();
    let mut removed = false;
    for part in existing.split(';') {
        if part.trim().is_empty() {
            continue;
        }
        if normalize_path_entry(part) == target_norm {
            removed = true;
        } else {
            kept.push(part);
        }
    }

    if !removed {
        return (existing.to_string(), false);
    }
    (kept.join(";"), true)
}

/// Read the current Windows registry `Path` value for `scope`.
pub fn read_registry_path(scope: InstallScope) -> Result<(String, REG_VALUE_TYPE)> {
    let (root, subkey) = scope.env_key();
    let wide_subkey = wide_null(subkey);
    let wide_val = wide_null("Path");

    let mut hkey: HKEY = ptr::null_mut();
    let open_res = unsafe {
        RegOpenKeyExW(
            root,
            wide_subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    };
    if open_res != ERROR_SUCCESS {
        return Err(PyHornetError::WindowsApi {
            api: "RegOpenKeyExW(Environment)",
            code: open_res,
        });
    }

    let mut value_type: REG_VALUE_TYPE = REG_EXPAND_SZ;
    let mut byte_len: u32 = 0;
    let query_len_res = unsafe {
        RegQueryValueExW(
            hkey,
            wide_val.as_ptr(),
            ptr::null_mut(),
            &mut value_type,
            ptr::null_mut(),
            &mut byte_len,
        )
    };

    if query_len_res == ERROR_FILE_NOT_FOUND {
        unsafe { RegCloseKey(hkey) };
        return Ok((String::new(), REG_EXPAND_SZ));
    }
    if query_len_res != ERROR_SUCCESS {
        unsafe { RegCloseKey(hkey) };
        return Err(PyHornetError::WindowsApi {
            api: "RegQueryValueExW(Path)",
            code: query_len_res,
        });
    }

    let u16_len = (byte_len as usize).div_ceil(2);
    let mut buf = vec![0u16; u16_len];
    let query_res = unsafe {
        RegQueryValueExW(
            hkey,
            wide_val.as_ptr(),
            ptr::null_mut(),
            &mut value_type,
            buf.as_mut_ptr().cast(),
            &mut byte_len,
        )
    };
    unsafe { RegCloseKey(hkey) };

    if query_res != ERROR_SUCCESS {
        return Err(PyHornetError::WindowsApi {
            api: "RegQueryValueExW(Path data)",
            code: query_res,
        });
    }

    while buf.last() == Some(&0) {
        buf.pop();
    }
    let val_type = if value_type == REG_SZ || value_type == REG_EXPAND_SZ {
        value_type
    } else {
        REG_EXPAND_SZ
    };
    Ok((String::from_utf16_lossy(&buf), val_type))
}

/// Write a new `Path` value back to the Windows registry for `scope` and broadcast `WM_SETTINGCHANGE`.
pub fn write_registry_path(scope: InstallScope, new_path: &str, value_type: REG_VALUE_TYPE) -> Result<()> {
    let (root, subkey) = scope.env_key();
    let wide_subkey = wide_null(subkey);
    let wide_val = wide_null("Path");
    let wide_data = wide_null(new_path);

    let mut hkey: HKEY = ptr::null_mut();
    let open_res = unsafe {
        RegOpenKeyExW(
            root,
            wide_subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open_res != ERROR_SUCCESS {
        return Err(PyHornetError::WindowsApi {
            api: "RegOpenKeyExW(Environment write)",
            code: open_res,
        });
    }

    let set_res = unsafe {
        RegSetValueExW(
            hkey,
            wide_val.as_ptr(),
            0,
            value_type,
            wide_data.as_ptr().cast(),
            (wide_data.len() * 2) as u32,
        )
    };
    unsafe { RegCloseKey(hkey) };

    if set_res != ERROR_SUCCESS {
        return Err(PyHornetError::WindowsApi {
            api: "RegSetValueExW(Path)",
            code: set_res,
        });
    }

    broadcast_environment_change();
    Ok(())
}

/// Safely add `cli_dir` to Windows `PATH` for `scope`. Returns `true` if PATH was modified.
pub fn add_cli_dir_to_windows_path(scope: InstallScope, cli_dir: &str) -> Result<bool> {
    let (existing, value_type) = read_registry_path(scope)?;
    let (updated, changed) = add_path_entry(&existing, cli_dir);
    if changed {
        write_registry_path(scope, &updated, value_type)?;
    }
    Ok(changed)
}

/// Safely remove ONLY `cli_dir` from Windows `PATH` for `scope`. Returns `true` if removed.
pub fn remove_cli_dir_from_windows_path(scope: InstallScope, cli_dir: &str) -> Result<bool> {
    let (existing, value_type) = read_registry_path(scope)?;
    let (updated, changed) = remove_path_entry(&existing, cli_dir);
    if changed {
        write_registry_path(scope, &updated, value_type)?;
    }
    Ok(changed)
}

/// Notify Windows Explorer and top-level windows that environment variables changed.
pub fn broadcast_environment_change() {
    let env_wide = wide_null("Environment");
    let mut result: usize = 0;
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            env_wide.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            3000,
            &mut result,
        );
    }
}

pub(crate) fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_cli_dir_preserving_all_existing_entries() {
        let existing = r"C:\Windows\System32;C:\Program Files\Git\cmd;%USERPROFILE%\.cargo\bin";
        let cli = r"C:\Program Files\PyHornet\cli";
        let (updated, changed) = add_path_entry(existing, cli);
        assert!(changed);
        assert_eq!(
            updated,
            r"C:\Windows\System32;C:\Program Files\Git\cmd;%USERPROFILE%\.cargo\bin;C:\Program Files\PyHornet\cli"
        );
    }

    #[test]
    fn avoids_duplicate_entries_across_reinstalls_and_trailing_slashes() {
        let existing = r"C:\Windows\System32;C:\Program Files\PyHornet\cli\;C:\Tools";
        let (updated, changed) = add_path_entry(existing, r"c:\program files\pyhornet\cli");
        assert!(!changed);
        assert_eq!(updated, existing);
    }

    #[test]
    fn removes_only_pyhornet_entry_on_uninstall() {
        let existing = r"C:\Windows\System32;C:\Program Files\PyHornet\cli;C:\Custom Dir\bin";
        let (updated, changed) = remove_path_entry(existing, r"C:\Program Files\PyHornet\cli\");
        assert!(changed);
        assert_eq!(updated, r"C:\Windows\System32;C:\Custom Dir\bin");
    }

    #[test]
    fn handles_paths_with_spaces_and_empty_existing_path() {
        let (updated, changed) = add_path_entry("", r"C:\Program Files\My PyHornet Test\cli");
        assert!(changed);
        assert_eq!(updated, r"C:\Program Files\My PyHornet Test\cli");

        let (removed, did_remove) = remove_path_entry(&updated, r"C:\Program Files\My PyHornet Test\cli");
        assert!(did_remove);
        assert_eq!(removed, "");
    }
}
