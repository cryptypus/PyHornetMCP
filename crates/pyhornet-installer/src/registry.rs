//! Windows Uninstall / Application Metadata registration (`HKLM` or `HKCU`).

use std::path::Path;
use std::ptr;

use pyhornet_core::{PyHornetError, Result};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_WRITE, REG_DWORD, REG_SZ,
    REG_VALUE_TYPE,
};

use crate::path_env::{wide_null, InstallScope};

pub const UNINSTALL_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PyHornet";

fn root_for_scope(scope: InstallScope) -> HKEY {
    match scope {
        InstallScope::User => HKEY_CURRENT_USER,
        InstallScope::Machine => HKEY_LOCAL_MACHINE,
    }
}

/// Register PyHornet in Windows "Installed Apps / Add or Remove Programs".
pub fn register_uninstall_entry(
    scope: InstallScope,
    install_dir: &Path,
    version: &str,
    estimated_size_kb: u32,
) -> Result<()> {
    let root = root_for_scope(scope);
    let wide_subkey = wide_null(UNINSTALL_SUBKEY);
    let mut hkey: HKEY = ptr::null_mut();

    let res = unsafe {
        RegCreateKeyExW(
            root,
            wide_subkey.as_ptr(),
            0,
            ptr::null(),
            0,
            KEY_WRITE,
            ptr::null(),
            &mut hkey,
            ptr::null_mut(),
        )
    };
    if res != ERROR_SUCCESS {
        return Err(PyHornetError::WindowsApi {
            api: "RegCreateKeyExW(Uninstall)",
            code: res,
        });
    }

    let install_str = install_dir.to_string_lossy().into_owned();
    let icon_path = install_dir
        .join("assets")
        .join("pyhornet.ico")
        .to_string_lossy()
        .into_owned();
    let uninstaller = install_dir.join("PyHornet-Uninstall.exe");
    let uninstall_cmd = format!("\"{}\" --uninstall", uninstaller.display());
    let quiet_uninstall_cmd = format!("\"{}\" --uninstall --silent", uninstaller.display());

    let write_all = (|| -> Result<()> {
        set_reg_sz(hkey, "DisplayName", "PyHornet")?;
        set_reg_sz(hkey, "DisplayVersion", version)?;
        set_reg_sz(hkey, "Publisher", "PyHornet Contributors")?;
        set_reg_sz(
            hkey,
            "Comments",
            "Windows Python inspection, debugging, profiling, and workflow platform",
        )?;
        set_reg_sz(hkey, "InstallLocation", &install_str)?;
        set_reg_sz(hkey, "DisplayIcon", &icon_path)?;
        set_reg_sz(hkey, "UninstallString", &uninstall_cmd)?;
        set_reg_sz(hkey, "QuietUninstallString", &quiet_uninstall_cmd)?;
        set_reg_dword(hkey, "EstimatedSize", estimated_size_kb)?;
        set_reg_dword(hkey, "NoModify", 1)?;
        set_reg_dword(hkey, "NoRepair", 1)?;
        Ok(())
    })();

    unsafe { RegCloseKey(hkey) };
    write_all
}

/// Remove PyHornet's Windows Uninstall registry entry.
pub fn remove_uninstall_entry(scope: InstallScope) -> Result<()> {
    let root = root_for_scope(scope);
    let wide_subkey = wide_null(UNINSTALL_SUBKEY);
    let res = unsafe { RegDeleteTreeW(root, wide_subkey.as_ptr()) };
    if res != ERROR_SUCCESS && res != ERROR_FILE_NOT_FOUND {
        return Err(PyHornetError::WindowsApi {
            api: "RegDeleteTreeW(Uninstall)",
            code: res,
        });
    }
    Ok(())
}

/// Detect an existing PyHornet installation directory from the registry (for smooth upgrades).
pub fn detect_existing_install_dir(scope: InstallScope) -> Option<String> {
    let root = root_for_scope(scope);
    let wide_subkey = wide_null(UNINSTALL_SUBKEY);
    let wide_val = wide_null("InstallLocation");
    let mut hkey: HKEY = ptr::null_mut();
    let res = unsafe { RegOpenKeyExW(root, wide_subkey.as_ptr(), 0, KEY_QUERY_VALUE, &mut hkey) };
    if res != ERROR_SUCCESS {
        return None;
    }
    let mut ty: REG_VALUE_TYPE = REG_SZ;
    let mut byte_len: u32 = 0;
    let q1 = unsafe {
        RegQueryValueExW(
            hkey,
            wide_val.as_ptr(),
            ptr::null_mut(),
            &mut ty,
            ptr::null_mut(),
            &mut byte_len,
        )
    };
    if q1 != ERROR_SUCCESS || byte_len == 0 {
        unsafe { RegCloseKey(hkey) };
        return None;
    }
    let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
    let q2 = unsafe {
        RegQueryValueExW(
            hkey,
            wide_val.as_ptr(),
            ptr::null_mut(),
            &mut ty,
            buf.as_mut_ptr().cast(),
            &mut byte_len,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if q2 != ERROR_SUCCESS {
        return None;
    }
    while buf.last() == Some(&0) {
        buf.pop();
    }
    let s = String::from_utf16_lossy(&buf);
    if s.is_empty() { None } else { Some(s) }
}

fn set_reg_sz(hkey: HKEY, name: &str, value: &str) -> Result<()> {
    let wname = wide_null(name);
    let wval = wide_null(value);
    let res = unsafe {
        RegSetValueExW(
            hkey,
            wname.as_ptr(),
            0,
            REG_SZ,
            wval.as_ptr().cast(),
            (wval.len() * 2) as u32,
        )
    };
    if res != ERROR_SUCCESS {
        return Err(PyHornetError::WindowsApi {
            api: "RegSetValueExW(SZ)",
            code: res,
        });
    }
    Ok(())
}

fn set_reg_dword(hkey: HKEY, name: &str, value: u32) -> Result<()> {
    let wname = wide_null(name);
    let bytes = value.to_le_bytes();
    let res = unsafe {
        RegSetValueExW(
            hkey,
            wname.as_ptr(),
            0,
            REG_DWORD,
            bytes.as_ptr(),
            bytes.len() as u32,
        )
    };
    if res != ERROR_SUCCESS {
        return Err(PyHornetError::WindowsApi {
            api: "RegSetValueExW(DWORD)",
            code: res,
        });
    }
    Ok(())
}
