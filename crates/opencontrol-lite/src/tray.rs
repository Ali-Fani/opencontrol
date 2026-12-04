use std::process::Command;
use std::sync::{Arc, Mutex, mpsc};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, IDI_APPLICATION, LoadIconW, MF_SEPARATOR,
    MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TrackPopupMenu, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WNDCLASSW,
};
use windows::core::PCWSTR;

const WM_TRAY_ICON: u32 = WM_APP + 1;
const CMD_SHOW: usize = 1001;
const CMD_SWITCH_FULL: usize = 1002;
const CMD_QUIT: usize = 1003;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "OpenControlLite";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    SwitchFull,
    Quit,
}

pub struct TrayHandle {
    hwnd: Arc<Mutex<Option<isize>>>,
}

impl TrayHandle {
    pub fn shutdown(&self) {
        if let Ok(guard) = self.hwnd.lock()
            && let Some(raw_hwnd) = *guard
        {
            unsafe {
                let _ = PostMessageW(Some(HWND(raw_hwnd as *mut _)), WM_DESTROY, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub fn start_tray(has_full_ui: bool, on_action: mpsc::Sender<TrayAction>) -> TrayHandle {
    let hwnd_holder = Arc::new(Mutex::new(None::<isize>));
    let hwnd_clone = hwnd_holder.clone();

    std::thread::spawn(move || {
        unsafe {
            let hinstance = GetModuleHandleW(None).unwrap_or_default();
            let class_name: Vec<u16> = "OpenControlLiteTrayClass\0".encode_utf16().collect();

            let wc = WNDCLASSW {
                lpfnWndProc: Some(tray_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&wc);

            let state = Box::new(TrayCtx {
                has_full_ui,
                tx: on_action,
            });
            let state_ptr = Box::into_raw(state);

            let hwnd = match CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(class_name.as_ptr()),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinstance.into()),
                Some(state_ptr as *const _),
            ) {
                Ok(h) => h,
                Err(_) => {
                    let _ = Box::from_raw(state_ptr);
                    return;
                }
            };

            if let Ok(mut guard) = hwnd_clone.lock() {
                *guard = Some(hwnd.0 as isize);
            }

            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAY_ICON,
                hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
                ..Default::default()
            };
            let tip: Vec<u16> = "OpenControl Lite".encode_utf16().collect();
            let len = tip.len().min(nid.szTip.len() - 1);
            nid.szTip[..len].copy_from_slice(&tip[..len]);
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }

            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = DestroyWindow(hwnd);
            let _ = Box::from_raw(state_ptr);
        }
    });

    TrayHandle { hwnd: hwnd_holder }
}

struct TrayCtx {
    has_full_ui: bool,
    tx: mpsc::Sender<TrayAction>,
}

static mut GLOBAL_TRAY_CTX: *mut TrayCtx = std::ptr::null_mut();

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if msg == windows::Win32::UI::WindowsAndMessaging::WM_NCCREATE {
            let cs = &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
            GLOBAL_TRAY_CTX = cs.lpCreateParams as *mut TrayCtx;
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }

        if msg == WM_TRAY_ICON {
            let event = lparam.0 as u32;
            if event == WM_LBUTTONDBLCLK {
                if !GLOBAL_TRAY_CTX.is_null() {
                    let _ = (*GLOBAL_TRAY_CTX).tx.send(TrayAction::Show);
                }
                return LRESULT(0);
            }
            if event == WM_RBUTTONUP {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                if let Ok(menu) = CreatePopupMenu() {
                    let show_txt: Vec<u16> = "Show OpenControl Lite\0".encode_utf16().collect();
                    let _ = AppendMenuW(menu, MF_STRING, CMD_SHOW, PCWSTR(show_txt.as_ptr()));
                    if !GLOBAL_TRAY_CTX.is_null() && (*GLOBAL_TRAY_CTX).has_full_ui {
                        let full_txt: Vec<u16> = "Switch to Full UI\0".encode_utf16().collect();
                        let _ = AppendMenuW(
                            menu,
                            MF_STRING,
                            CMD_SWITCH_FULL,
                            PCWSTR(full_txt.as_ptr()),
                        );
                    }
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                    let quit_txt: Vec<u16> = "Quit\0".encode_utf16().collect();
                    let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, PCWSTR(quit_txt.as_ptr()));

                    let _ = SetForegroundWindow(hwnd);
                    let _ = TrackPopupMenu(
                        menu,
                        TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                        pt.x,
                        pt.y,
                        None,
                        hwnd,
                        None,
                    );
                    let _ = DestroyMenu(menu);
                }
                return LRESULT(0);
            }
        }

        if msg == WM_COMMAND {
            let cmd = wparam.0 & 0xFFFF;
            if !GLOBAL_TRAY_CTX.is_null() {
                match cmd {
                    CMD_SHOW => {
                        let _ = (*GLOBAL_TRAY_CTX).tx.send(TrayAction::Show);
                    }
                    CMD_SWITCH_FULL => {
                        let _ = (*GLOBAL_TRAY_CTX).tx.send(TrayAction::SwitchFull);
                    }
                    CMD_QUIT => {
                        let _ = (*GLOBAL_TRAY_CTX).tx.send(TrayAction::Quit);
                    }
                    _ => {}
                }
            }
            return LRESULT(0);
        }

        if msg == WM_DESTROY {
            PostQuitMessage(0);
            return LRESULT(0);
        }

        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

pub fn is_launch_at_startup() -> bool {
    Command::new("reg")
        .args(["query", RUN_KEY, "/v", RUN_VALUE])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn set_launch_at_startup(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let val = format!("\"{}\" --minimized", exe.display());
        let out = Command::new("reg")
            .args([
                "add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &val, "/f",
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err("Failed to add startup registry key.".to_string());
        }
    } else {
        let _ = Command::new("reg")
            .args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"])
            .output();
    }
    Ok(())
}
