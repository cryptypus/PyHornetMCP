#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::ptr;
use std::sync::Mutex;
use std::thread;

use pyhornet_installer::engine::{
    is_directory_writable, run_install, run_uninstall, InstallOptions, InstallSummary, APP_VERSION,
};
use pyhornet_installer::path_env::InstallScope;
use pyhornet_installer::registry::detect_existing_install_dir;
use windows_sys::Win32::Foundation::{
    HWND, LPARAM, LRESULT, MAX_PATH, RECT, TRUE, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, FillRect, SelectObject,
    SetBkMode, SetTextColor, TextOutW, HBRUSH, HFONT, PAINTSTRUCT, TRANSPARENT,
};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
    PBM_SETPOS, PBM_SETRANGE,
};
use windows_sys::Win32::UI::Shell::{
    SHBrowseForFolderW, SHGetPathFromIDListW, ShellExecuteW, BIF_NEWDIALOGSTYLE,
    BIF_RETURNONLYFSDIRS, BROWSEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, DrawIconEx, GetMessageW,
    GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, LoadCursorW, LoadImageW, MessageBoxW,
    PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetWindowTextW, ShowWindow,
    TranslateMessage, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON,
    CW_USEDEFAULT, DI_NORMAL, ES_AUTOHSCROLL, HICON, IDC_ARROW, IDYES, IMAGE_ICON, MB_ICONERROR,
    MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO, MSG, SM_CXSCREEN, SM_CYSCREEN,
    SW_HIDE, SW_SHOW, WM_APP, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_PAINT, WM_SETFONT,
    WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

static PAYLOAD_ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pyhornet_payload.zip"));

const ID_EDIT_DIR: usize = 101;
const ID_BTN_BROWSE: usize = 102;
const ID_CHK_PATH: usize = 103;
const ID_CHK_DESKTOP: usize = 104;
const ID_CHK_STARTMENU: usize = 105;
const ID_BTN_INSTALL: usize = 106;
const ID_BTN_CANCEL: usize = 107;
const ID_PROGRESS: usize = 108;
const ID_STATUS: usize = 109;
const ID_CHK_LAUNCH: usize = 110;
const ID_BTN_FINISH: usize = 111;
const ID_SUMMARY: usize = 112;

const WM_APP_PROGRESS: u32 = WM_APP + 1;
const WM_APP_DONE: u32 = WM_APP + 2;
const WM_APP_FAILED: u32 = WM_APP + 3;

const BST_CHECKED: usize = 1;

#[derive(Debug, Clone)]
struct CliFlags {
    uninstall: bool,
    silent: bool,
    install_dir: Option<PathBuf>,
    add_to_path: bool,
    desktop_shortcut: bool,
    start_menu: bool,
    register_windows: bool,
    scope: Option<InstallScope>,
}

fn parse_cli_flags() -> CliFlags {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut flags = CliFlags {
        uninstall: false,
        silent: false,
        install_dir: None,
        add_to_path: true,
        desktop_shortcut: true,
        start_menu: true,
        register_windows: true,
        scope: None,
    };

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--uninstall" => flags.uninstall = true,
            "--silent" | "/S" | "/quiet" => flags.silent = true,
            "--no-path" => flags.add_to_path = false,
            "--add-path" => flags.add_to_path = true,
            "--no-desktop-shortcut" => flags.desktop_shortcut = false,
            "--no-start-menu" => flags.start_menu = false,
            "--no-registry" => flags.register_windows = false,
            "--install-dir" if i + 1 < args.len() => {
                flags.install_dir = Some(PathBuf::from(&args[i + 1]));
                i += 1;
            }
            "--scope" if i + 1 < args.len() => {
                flags.scope = match args[i + 1].to_ascii_lowercase().as_str() {
                    "machine" | "system" => Some(InstallScope::Machine),
                    "user" => Some(InstallScope::User),
                    _ => None,
                };
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    flags
}

fn main() -> ExitCode {
    let flags = parse_cli_flags();

    if flags.uninstall {
        return run_uninstall_flow(&flags);
    }
    if flags.silent {
        return run_silent_install(&flags);
    }

    run_gui_installer(&flags)
}

fn resolve_default_dir(flags: &CliFlags) -> PathBuf {
    if let Some(dir) = &flags.install_dir {
        return dir.clone();
    }
    if let Some(scope) = flags.scope {
        if let Some(existing) = detect_existing_install_dir(scope) {
            return PathBuf::from(existing);
        }
        return InstallOptions::default_install_dir(scope);
    }
    if let Some(existing) = detect_existing_install_dir(InstallScope::Machine)
        .or_else(|| detect_existing_install_dir(InstallScope::User))
    {
        return PathBuf::from(existing);
    }
    InstallOptions::default_install_dir(InstallScope::Machine)
}

fn infer_scope(dir: &Path, explicit: Option<InstallScope>) -> InstallScope {
    if let Some(s) = explicit {
        return s;
    }
    let lower = dir.to_string_lossy().to_ascii_lowercase();
    if lower.starts_with(r"c:\program files") {
        InstallScope::Machine
    } else {
        InstallScope::User
    }
}

fn run_silent_install(flags: &CliFlags) -> ExitCode {
    let install_dir = resolve_default_dir(flags);
    let scope = infer_scope(&install_dir, flags.scope);
    let opts = InstallOptions {
        install_dir,
        scope,
        add_to_path: flags.add_to_path,
        create_desktop_shortcut: flags.desktop_shortcut,
        create_start_menu_shortcuts: flags.start_menu,
        register_in_windows: flags.register_windows,
        copy_uninstaller_from: std::env::current_exe().ok(),
    };

    match run_install(PAYLOAD_ZIP, &opts, |_, _| {}) {
        Ok(_) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("PyHornet Setup failed: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_uninstall_flow(flags: &CliFlags) -> ExitCode {
    let install_dir = flags
        .install_dir
        .clone()
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(PathBuf::from))
                .filter(|d| d.join("config").join("install-manifest.json").is_file())
        })
        .or_else(|| detect_existing_install_dir(InstallScope::Machine).map(PathBuf::from))
        .or_else(|| detect_existing_install_dir(InstallScope::User).map(PathBuf::from));

    let Some(dir) = install_dir else {
        if !flags.silent {
            show_msgbox(
                ptr::null_mut(),
                "PyHornet Uninstall",
                "Could not locate an installed PyHornet manifest to uninstall.",
                MB_OK | MB_ICONERROR,
            );
        }
        return ExitCode::FAILURE;
    };

    if !flags.silent {
        let prompt = format!(
            "Uninstall PyHornet from:\n{}\n\nThis removes PyHornet CLI, PyHornet Studio, shortcuts, and PyHornet's Windows PATH entry.",
            dir.display()
        );
        let choice = show_msgbox(
            ptr::null_mut(),
            "Uninstall PyHornet",
            &prompt,
            MB_YESNO | MB_ICONQUESTION,
        );
        if choice != IDYES {
            return ExitCode::SUCCESS;
        }
    }

    match run_uninstall(&dir, |_, _| {}) {
        Ok(()) => {
            // Schedule self-removal of PyHornet-Uninstall.exe if running from inside install_dir.
            if let Ok(cur) = std::env::current_exe()
                && cur.starts_with(&dir)
            {
                let _ = pyhornet_core::hidden_command("cmd.exe")
                    .args([
                        "/C",
                        &format!(
                            "ping 127.0.0.1 -n 2 >nul & del /F /Q \"{}\" & rmdir /S /Q \"{}\"",
                            cur.display(),
                            dir.display()
                        ),
                    ])
                    .spawn();
            }
            if !flags.silent {
                show_msgbox(
                    ptr::null_mut(),
                    "PyHornet Uninstalled",
                    "PyHornet has been cleanly removed from your system.",
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            if !flags.silent {
                show_msgbox(
                    ptr::null_mut(),
                    "Uninstall Failed",
                    &format!("Failed to uninstall PyHornet:\n{err}"),
                    MB_OK | MB_ICONERROR,
                );
            }
            ExitCode::FAILURE
        }
    }
}

// ---- Native Win32 Setup GUI ----

struct UiState {
    default_dir: PathBuf,
    explicit_scope: Option<InstallScope>,
    header_brush: HBRUSH,
    amber_brush: HBRUSH,
    title_font: HFONT,
    ui_font: HFONT,
    icon_large: HICON,
    hwnd_label_dir: HWND,
    hwnd_edit_dir: HWND,
    hwnd_btn_browse: HWND,
    hwnd_chk_path: HWND,
    hwnd_chk_desktop: HWND,
    hwnd_chk_startmenu: HWND,
    hwnd_btn_install: HWND,
    hwnd_btn_cancel: HWND,
    hwnd_progress: HWND,
    hwnd_status: HWND,
    hwnd_summary: HWND,
    hwnd_chk_launch: HWND,
    hwnd_btn_finish: HWND,
    last_status: String,
    summary: Option<InstallSummary>,
    last_error: Option<String>,
    installing: bool,
}

static UI_STATE: Mutex<Option<UiState>> = Mutex::new(None);
// Raw pointer handles inside UiState are only accessed on the Win32 UI thread.
unsafe impl Send for UiState {}

fn run_gui_installer(flags: &CliFlags) -> ExitCode {
    unsafe {
        let _ = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&icc);

        let hinstance = GetModuleHandleW(ptr::null());
        let icon_large = LoadImageW(
            hinstance,
            1usize as *const u16,
            IMAGE_ICON,
            40,
            40,
            0,
        ) as HICON;
        let icon_small = LoadImageW(
            hinstance,
            1usize as *const u16,
            IMAGE_ICON,
            16,
            16,
            0,
        ) as HICON;

        let class_name = wide_null("PyHornetSetupWindow");
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: icon_small,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: (windows_sys::Win32::Graphics::Gdi::COLOR_BTNFACE + 1) as HBRUSH,
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let default_dir = resolve_default_dir(flags);
        let header_brush = CreateSolidBrush(0x001a1614); // RGB(20,22,26)
        let amber_brush = CreateSolidBrush(0x000b9ef5); // RGB(245,158,11)
        let title_font = create_segoe_font(-20, 700);
        let ui_font = create_segoe_font(-14, 400);

        *UI_STATE.lock().unwrap() = Some(UiState {
            default_dir,
            explicit_scope: flags.scope,
            header_brush,
            amber_brush,
            title_font,
            ui_font,
            icon_large,
            hwnd_label_dir: ptr::null_mut(),
            hwnd_edit_dir: ptr::null_mut(),
            hwnd_btn_browse: ptr::null_mut(),
            hwnd_chk_path: ptr::null_mut(),
            hwnd_chk_desktop: ptr::null_mut(),
            hwnd_chk_startmenu: ptr::null_mut(),
            hwnd_btn_install: ptr::null_mut(),
            hwnd_btn_cancel: ptr::null_mut(),
            hwnd_progress: ptr::null_mut(),
            hwnd_status: ptr::null_mut(),
            hwnd_summary: ptr::null_mut(),
            hwnd_chk_launch: ptr::null_mut(),
            hwnd_btn_finish: ptr::null_mut(),
            last_status: String::new(),
            summary: None,
            last_error: None,
            installing: false,
        });

        let w = 540;
        let h = 390;
        let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
        let title = wide_null(&format!("PyHornet {APP_VERSION} Setup"));

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE,
            x.max(CW_USEDEFAULT),
            y.max(CW_USEDEFAULT),
            w,
            h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinstance,
            ptr::null(),
        );

        ShowWindow(hwnd, SW_SHOW);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if let Some(st) = UI_STATE.lock().unwrap().take() {
            DeleteObject(st.header_brush);
            DeleteObject(st.amber_brush);
            DeleteObject(st.title_font);
            DeleteObject(st.ui_font);
        }
        CoUninitialize();
    }
    ExitCode::SUCCESS
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            on_create(hwnd);
            0
        }
        WM_PAINT => {
            on_paint(hwnd);
            0
        }
        WM_COMMAND => {
            let control_id = wparam & 0xffff;
            match control_id {
                ID_BTN_BROWSE => on_browse(hwnd),
                ID_BTN_INSTALL => on_start_install(hwnd),
                ID_BTN_CANCEL => unsafe { DestroyWindow(hwnd); },
                ID_BTN_FINISH => on_finish(hwnd),
                _ => {}
            }
            0
        }
        WM_APP_PROGRESS => {
            let pct = wparam as usize;
            let guard = UI_STATE.lock().unwrap();
            if let Some(st) = guard.as_ref() {
                unsafe {
                    SendMessageW(st.hwnd_progress, PBM_SETPOS, pct, 0);
                    let w = wide_null(&st.last_status);
                    SetWindowTextW(st.hwnd_status, w.as_ptr());
                }
            }
            0
        }
        WM_APP_DONE => {
            switch_to_complete_view();
            0
        }
        WM_APP_FAILED => {
            let err_msg = UI_STATE
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|st| {
                    st.installing = false;
                    st.last_error.clone()
                })
                .unwrap_or_else(|| "Unknown installation error.".to_string());
            show_msgbox(
                hwnd,
                "PyHornet Installation Failed",
                &err_msg,
                MB_OK | MB_ICONERROR,
            );
            switch_to_setup_view();
            0
        }
        WM_CLOSE => {
            let busy = UI_STATE
                .lock()
                .unwrap()
                .as_ref()
                .map(|s| s.installing)
                .unwrap_or(false);
            if !busy {
                unsafe { DestroyWindow(hwnd) };
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn on_create(hwnd: HWND) {
    let mut guard = UI_STATE.lock().unwrap();
    let Some(st) = guard.as_mut() else { return };
    let font = st.ui_font;

    unsafe {
        let hinst = GetModuleHandleW(ptr::null());

        st.hwnd_label_dir = create_ctrl(
            hinst, hwnd, "STATIC", "Installation Folder:", WS_CHILD | WS_VISIBLE,
            24, 96, 200, 20, 0, font,
        );
        st.hwnd_edit_dir = create_ctrl(
            hinst, hwnd, "EDIT", &st.default_dir.to_string_lossy(),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            24, 120, 390, 26, ID_EDIT_DIR, font,
        );
        st.hwnd_btn_browse = create_ctrl(
            hinst, hwnd, "BUTTON", "Browse...",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            422, 119, 88, 28, ID_BTN_BROWSE, font,
        );

        st.hwnd_chk_path = create_ctrl(
            hinst, hwnd, "BUTTON", "Add PyHornet CLI to Windows PATH (recommended)",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            24, 166, 460, 22, ID_CHK_PATH, font,
        );
        SendMessageW(st.hwnd_chk_path, BM_SETCHECK, BST_CHECKED, 0);

        st.hwnd_chk_desktop = create_ctrl(
            hinst, hwnd, "BUTTON", "Create Desktop shortcut for PyHornet Studio",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            24, 196, 460, 22, ID_CHK_DESKTOP, font,
        );
        SendMessageW(st.hwnd_chk_desktop, BM_SETCHECK, BST_CHECKED, 0);

        st.hwnd_chk_startmenu = create_ctrl(
            hinst, hwnd, "BUTTON", "Create Start Menu shortcuts (Studio && Uninstall)",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            24, 226, 460, 22, ID_CHK_STARTMENU, font,
        );
        SendMessageW(st.hwnd_chk_startmenu, BM_SETCHECK, BST_CHECKED, 0);

        st.hwnd_btn_install = create_ctrl(
            hinst, hwnd, "BUTTON", "Install",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            326, 304, 88, 30, ID_BTN_INSTALL, font,
        );
        st.hwnd_btn_cancel = create_ctrl(
            hinst, hwnd, "BUTTON", "Cancel",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            422, 304, 88, 30, ID_BTN_CANCEL, font,
        );

        // Progress view controls (hidden initially)
        st.hwnd_status = create_ctrl(
            hinst, hwnd, "STATIC", "Preparing installation...", WS_CHILD,
            24, 128, 486, 22, ID_STATUS, font,
        );
        st.hwnd_progress = create_ctrl(
            hinst, hwnd, "msctls_progress32", "", WS_CHILD,
            24, 158, 486, 24, ID_PROGRESS, font,
        );
        SendMessageW(st.hwnd_progress, PBM_SETRANGE, 0, (100 << 16) as isize);

        // Completion view controls (hidden initially)
        st.hwnd_summary = create_ctrl(
            hinst, hwnd, "STATIC", "", WS_CHILD,
            24, 102, 486, 130, ID_SUMMARY, font,
        );
        st.hwnd_chk_launch = create_ctrl(
            hinst, hwnd, "BUTTON", "Launch PyHornet Studio",
            WS_CHILD | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            24, 246, 260, 22, ID_CHK_LAUNCH, font,
        );
        SendMessageW(st.hwnd_chk_launch, BM_SETCHECK, BST_CHECKED, 0);

        st.hwnd_btn_finish = create_ctrl(
            hinst, hwnd, "BUTTON", "Finish",
            WS_CHILD | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            422, 304, 88, 30, ID_BTN_FINISH, font,
        );
    }
}

fn on_paint(hwnd: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        let guard = UI_STATE.lock().unwrap();
        if let Some(st) = guard.as_ref() {
            let header_rect = RECT { left: 0, top: 0, right: 560, bottom: 74 };
            FillRect(hdc, &header_rect, st.header_brush);
            let accent_bar = RECT { left: 0, top: 74, right: 560, bottom: 77 };
            FillRect(hdc, &accent_bar, st.amber_brush);

            if !st.icon_large.is_null() {
                DrawIconEx(hdc, 20, 17, st.icon_large, 40, 40, 0, ptr::null_mut(), DI_NORMAL);
            }

            SetBkMode(hdc, TRANSPARENT as i32);
            let prev_font = SelectObject(hdc, st.title_font);
            SetTextColor(hdc, 0x00f3ede6); // #e6edf3
            let title = wide_null("PyHornet");
            TextOutW(hdc, 74, 14, title.as_ptr(), (title.len() - 1) as i32);

            SelectObject(hdc, st.ui_font);
            SetTextColor(hdc, 0x00aea39b); // #9ba3ae
            let sub = wide_null("Windows Python inspection, debugging, profiling & workflow platform");
            TextOutW(hdc, 74, 42, sub.as_ptr(), (sub.len() - 1) as i32);
            SelectObject(hdc, prev_font);
        }
        EndPaint(hwnd, &ps);
    }
}

fn on_browse(hwnd: HWND) {
    unsafe {
        let title = wide_null("Select PyHornet Installation Folder");
        let mut bi: BROWSEINFOW = std::mem::zeroed();
        bi.hwndOwner = hwnd;
        bi.lpszTitle = title.as_ptr();
        bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;

        let pidl = SHBrowseForFolderW(&mut bi);
        if !pidl.is_null() {
            let mut path_buf = [0u16; MAX_PATH as usize];
            if SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr()) != 0 {
                let len = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
                let chosen = PathBuf::from(String::from_utf16_lossy(&path_buf[..len]));
                let final_dir = if chosen
                    .file_name()
                    .map(|n| n.to_string_lossy().eq_ignore_ascii_case("PyHornet"))
                    .unwrap_or(false)
                {
                    chosen
                } else {
                    chosen.join("PyHornet")
                };
                if let Some(st) = UI_STATE.lock().unwrap().as_ref() {
                    let w = wide_null(&final_dir.to_string_lossy());
                    SetWindowTextW(st.hwnd_edit_dir, w.as_ptr());
                }
            }
            CoTaskMemFree(pidl.cast::<c_void>());
        }
    }
}

fn on_start_install(hwnd: HWND) {
    let (install_dir, scope, add_to_path, desktop, start_menu) = {
        let guard = UI_STATE.lock().unwrap();
        let Some(st) = guard.as_ref() else { return };
        let dir = PathBuf::from(read_window_text(st.hwnd_edit_dir).trim());
        let scope = infer_scope(&dir, st.explicit_scope);
        let add_path = unsafe { SendMessageW(st.hwnd_chk_path, BM_GETCHECK, 0, 0) } as usize == BST_CHECKED;
        let desk = unsafe { SendMessageW(st.hwnd_chk_desktop, BM_GETCHECK, 0, 0) } as usize == BST_CHECKED;
        let start = unsafe { SendMessageW(st.hwnd_chk_startmenu, BM_GETCHECK, 0, 0) } as usize == BST_CHECKED;
        (dir, scope, add_path, desk, start)
    };

    if install_dir.as_os_str().is_empty() {
        show_msgbox(hwnd, "Invalid Path", "Please choose an installation folder.", MB_OK | MB_ICONERROR);
        return;
    }

    // If the target folder requires Administrator permissions (e.g. C:\Program Files\PyHornet),
    // offer automatic UAC elevation or let the user pick a per-user folder.
    if !is_directory_writable(&install_dir) {
        let choice = show_msgbox(
            hwnd,
            "Administrator Permission Required",
            &format!(
                "Installing to '{}' requires Administrator permission.\n\nClick Yes to restart PyHornet Setup as Administrator, or No to choose a different folder (such as under your user profile).",
                install_dir.display()
            ),
            MB_YESNO | MB_ICONQUESTION,
        );
        if choice == IDYES {
            if relaunch_elevated(&install_dir) {
                unsafe { DestroyWindow(hwnd) };
            }
        }
        return;
    }

    switch_to_progress_view();
    let hwnd_raw = hwnd as usize;
    let opts = InstallOptions {
        install_dir,
        scope,
        add_to_path,
        create_desktop_shortcut: desktop,
        create_start_menu_shortcuts: start_menu,
        register_in_windows: true,
        copy_uninstaller_from: std::env::current_exe().ok(),
    };

    thread::spawn(move || {
        let target_hwnd = hwnd_raw as HWND;
        let result = run_install(PAYLOAD_ZIP, &opts, |pct, msg| {
            if let Ok(mut g) = UI_STATE.lock()
                && let Some(st) = g.as_mut()
            {
                st.last_status = msg.to_string();
            }
            unsafe { PostMessageW(target_hwnd, WM_APP_PROGRESS, pct as usize, 0) };
        });

        match result {
            Ok(summary) => {
                if let Ok(mut g) = UI_STATE.lock()
                    && let Some(st) = g.as_mut()
                {
                    st.installing = false;
                    st.summary = Some(summary);
                }
                unsafe { PostMessageW(target_hwnd, WM_APP_DONE, 0, 0) };
            }
            Err(err) => {
                if let Ok(mut g) = UI_STATE.lock()
                    && let Some(st) = g.as_mut()
                {
                    st.installing = false;
                    st.last_error = Some(err.to_string());
                }
                unsafe { PostMessageW(target_hwnd, WM_APP_FAILED, 0, 0) };
            }
        }
    });
}

fn on_finish(hwnd: HWND) {
    let launch_studio = {
        let guard = UI_STATE.lock().unwrap();
        guard.as_ref().and_then(|st| {
            let checked = unsafe { SendMessageW(st.hwnd_chk_launch, BM_GETCHECK, 0, 0) } as usize
                == BST_CHECKED;
            if checked {
                st.summary.as_ref().map(|s| s.studio_exe.clone())
            } else {
                None
            }
        })
    };

    if let Some(studio_exe) = launch_studio
        && studio_exe.is_file()
    {
        let _ = Command::new(&studio_exe).spawn();
    }
    unsafe { DestroyWindow(hwnd) };
}

fn switch_to_setup_view() {
    let guard = UI_STATE.lock().unwrap();
    let Some(st) = guard.as_ref() else { return };
    unsafe {
        for h in [
            st.hwnd_label_dir, st.hwnd_edit_dir, st.hwnd_btn_browse,
            st.hwnd_chk_path, st.hwnd_chk_desktop, st.hwnd_chk_startmenu,
            st.hwnd_btn_install, st.hwnd_btn_cancel,
        ] {
            ShowWindow(h, SW_SHOW);
        }
        for h in [st.hwnd_status, st.hwnd_progress, st.hwnd_summary, st.hwnd_chk_launch, st.hwnd_btn_finish] {
            ShowWindow(h, SW_HIDE);
        }
    }
}

fn switch_to_progress_view() {
    let mut guard = UI_STATE.lock().unwrap();
    let Some(st) = guard.as_mut() else { return };
    st.installing = true;
    unsafe {
        for h in [
            st.hwnd_label_dir, st.hwnd_edit_dir, st.hwnd_btn_browse,
            st.hwnd_chk_path, st.hwnd_chk_desktop, st.hwnd_chk_startmenu,
            st.hwnd_btn_install, st.hwnd_btn_cancel,
        ] {
            ShowWindow(h, SW_HIDE);
        }
        ShowWindow(st.hwnd_status, SW_SHOW);
        ShowWindow(st.hwnd_progress, SW_SHOW);
    }
}

fn switch_to_complete_view() {
    let guard = UI_STATE.lock().unwrap();
    let Some(st) = guard.as_ref() else { return };
    let text = if let Some(ref s) = st.summary {
        let path_note = if s.path_updated {
            "\n\nPyHornet CLI was added to Windows PATH. Already-open terminals (PowerShell, Command Prompt, Windows Terminal) may need to be restarted before 'pyhornet' is recognized."
        } else {
            "\n\nPyHornet CLI is ready. Restart already-open terminals if PATH was updated."
        };
        format!(
            "PyHornet {} was installed successfully.\n\nCLI: {}\nStudio: {}{}",
            APP_VERSION,
            s.cli_exe.display(),
            s.studio_exe.display(),
            path_note
        )
    } else {
        "PyHornet installation completed.".to_string()
    };

    unsafe {
        ShowWindow(st.hwnd_status, SW_HIDE);
        ShowWindow(st.hwnd_progress, SW_HIDE);
        let w = wide_null(&text);
        SetWindowTextW(st.hwnd_summary, w.as_ptr());
        ShowWindow(st.hwnd_summary, SW_SHOW);
        ShowWindow(st.hwnd_chk_launch, SW_SHOW);
        ShowWindow(st.hwnd_btn_finish, SW_SHOW);
    }
}

fn relaunch_elevated(install_dir: &Path) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let verb = wide_null("runas");
    let file = wide_null(&exe.to_string_lossy());
    let params = wide_null(&format!("--install-dir \"{}\"", install_dir.display()));
    let res = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            ptr::null(),
            SW_SHOW,
        )
    };
    (res as isize) > 32
}

#[allow(clippy::too_many_arguments)]
unsafe fn create_ctrl(
    hinst: *mut c_void,
    parent: HWND,
    class: &str,
    text: &str,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: usize,
    font: HFONT,
) -> HWND {
    let wc = wide_null(class);
    let wt = wide_null(text);
    let ctrl = unsafe {
        CreateWindowExW(
            0,
            wc.as_ptr(),
            wt.as_ptr(),
            style,
            x,
            y,
            w,
            h,
            parent,
            id as *mut c_void,
            hinst,
            ptr::null(),
        )
    };
    unsafe { SendMessageW(ctrl, WM_SETFONT, font as usize, TRUE as isize) };
    ctrl
}

unsafe fn create_segoe_font(height: i32, weight: i32) -> HFONT {
    let face = wide_null("Segoe UI");
    unsafe {
        CreateFontW(
            height, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr(),
        )
    }
}

fn read_window_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

fn show_msgbox(hwnd: HWND, title: &str, text: &str, flags: u32) -> i32 {
    let wt = wide_null(title);
    let wm = wide_null(text);
    unsafe { MessageBoxW(hwnd, wm.as_ptr(), wt.as_ptr(), flags) }
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
