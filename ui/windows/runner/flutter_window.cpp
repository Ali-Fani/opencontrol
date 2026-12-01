#include "flutter_window.h"

#include <commctrl.h>
#include <dwmapi.h>
#include <flutter/standard_method_codec.h>
#include <flutter_windows.h>
#include <shellapi.h>
#include <windowsx.h>

#include <algorithm>
#include <cwchar>
#include <optional>
#include <string>

#include "flutter/generated_plugin_registrant.h"
#include "resource.h"

namespace {
constexpr UINT kWmTrayIcon = WM_APP + 101;
constexpr UINT kTrayIconId = 1;
constexpr UINT kTrayMenuOpen = 40101;
constexpr UINT kTrayMenuQuit = 40102;
constexpr UINT_PTR kChildResizeSubclassId = 1;
constexpr int kResizeBorderDip = 6;
constexpr int kTitleBarHeightDip = 38;
constexpr int kCaptionButtonWidthDip = 44;

int GetResizeBorderPx(HWND hwnd) noexcept {
  UINT dpi = FlutterDesktopGetDpiForHWND(hwnd);
  if (dpi == 0) {
    dpi = 96;
  }
  return (std::max)(4, MulDiv(kResizeBorderDip, static_cast<int>(dpi), 96));
}

bool IsPointInMaxButton(HWND parent, POINT pt_screen) noexcept {
  if (parent == nullptr) return false;
  RECT client_rc{};
  if (!GetClientRect(parent, &client_rc)) return false;

  POINT pt_client = pt_screen;
  if (!ScreenToClient(parent, &pt_client)) return false;

  UINT dpi = FlutterDesktopGetDpiForHWND(parent);
  if (dpi == 0) {
    dpi = 96;
  }
  const int bar_h = MulDiv(kTitleBarHeightDip, static_cast<int>(dpi), 96);
  const int btn_w = MulDiv(kCaptionButtonWidthDip, static_cast<int>(dpi), 96);
  const int top = IsZoomed(parent) ? 0 : GetResizeBorderPx(parent);

  return pt_client.x >= client_rc.right - 2 * btn_w &&
         pt_client.x < client_rc.right - btn_w && pt_client.y >= top &&
         pt_client.y < bar_h;
}

LRESULT CALLBACK ChildResizeSubclassProc(HWND hwnd, UINT message,
                                          WPARAM wparam, LPARAM lparam,
                                          UINT_PTR subclass_id,
                                          DWORD_PTR /*ref_data*/) noexcept {
  if (message == WM_NCHITTEST) {
    HWND parent = GetParent(hwnd);
    if (parent != nullptr) {
      const int x = GET_X_LPARAM(lparam);
      const int y = GET_Y_LPARAM(lparam);
      RECT rc{};
      if (!IsZoomed(parent) && GetWindowRect(parent, &rc)) {
        const int border = GetResizeBorderPx(parent);
        if (x < rc.left + border || x >= rc.right - border ||
            y < rc.top + border || y >= rc.bottom - border) {
          return HTTRANSPARENT;
        }
      }
      if (IsPointInMaxButton(parent, POINT{x, y})) {
        return HTTRANSPARENT;
      }
    }
  } else if (message == WM_NCDESTROY) {
    RemoveWindowSubclass(hwnd, ChildResizeSubclassProc, subclass_id);
  }
  return DefSubclassProc(hwnd, message, wparam, lparam);
}
}  // namespace

void FlutterWindow::SetMaxButtonHovered(bool hovered) {
  if (hovered == max_button_hovered_) return;
  max_button_hovered_ = hovered;
  if (window_channel_) {
    window_channel_->InvokeMethod(
        "onMaxButtonHover", std::make_unique<flutter::EncodableValue>(hovered));
  }
}

FlutterWindow::FlutterWindow(const flutter::DartProject& project)
    : project_(project) {}

FlutterWindow::~FlutterWindow() {}

void FlutterWindow::EnsureTrayIcon(HWND hwnd) {
  if (tray_added_) return;
  ZeroMemory(&tray_data_, sizeof(tray_data_));
  tray_data_.cbSize = sizeof(NOTIFYICONDATAW);
  tray_data_.hWnd = hwnd;
  tray_data_.uID = kTrayIconId;
  tray_data_.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
  tray_data_.uCallbackMessage = kWmTrayIcon;
  tray_data_.hIcon =
      LoadIcon(GetModuleHandle(nullptr), MAKEINTRESOURCE(IDI_APP_ICON));
  wcsncpy_s(tray_data_.szTip, L"OpenControl", _TRUNCATE);
  if (Shell_NotifyIconW(NIM_ADD, &tray_data_)) {
    tray_added_ = true;
  }
}

void FlutterWindow::RemoveTrayIcon() {
  if (!tray_added_) return;
  Shell_NotifyIconW(NIM_DELETE, &tray_data_);
  tray_added_ = false;
}

void FlutterWindow::ShowFromTray(HWND hwnd) {
  ShowWindow(hwnd, SW_SHOW);
  if (IsIconic(hwnd)) {
    ShowWindow(hwnd, SW_RESTORE);
  }
  SetForegroundWindow(hwnd);
}

void FlutterWindow::HideToTray(HWND hwnd) {
  EnsureTrayIcon(hwnd);
  ShowWindow(hwnd, SW_HIDE);
}

void FlutterWindow::ShowTrayContextMenu(HWND hwnd) {
  POINT pt{};
  GetCursorPos(&pt);
  HMENU menu = CreatePopupMenu();
  if (!menu) return;
  AppendMenuW(menu, MF_STRING, kTrayMenuOpen, L"Open OpenControl");
  AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
  AppendMenuW(menu, MF_STRING, kTrayMenuQuit, L"Quit OpenControl");

  SetForegroundWindow(hwnd);
  TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd,
                 nullptr);
  PostMessage(hwnd, WM_NULL, 0, 0);
  DestroyMenu(menu);
}

bool FlutterWindow::OnCreate() {
  if (!Win32Window::OnCreate()) {
    return false;
  }

  RECT frame = GetClientArea();

  // The size here must match the window dimensions to avoid unnecessary surface
  // creation / destruction in the startup path.
  flutter_controller_ = std::make_unique<flutter::FlutterViewController>(
      frame.right - frame.left, frame.bottom - frame.top, project_);
  // Ensure that basic setup of the controller was successful.
  if (!flutter_controller_->engine() || !flutter_controller_->view()) {
    return false;
  }
  RegisterPlugins(flutter_controller_->engine());
  child_hwnd_ = flutter_controller_->view()->GetNativeWindow();
  SetChildContent(child_hwnd_);
  if (child_hwnd_ != nullptr) {
    SetWindowSubclass(child_hwnd_, ChildResizeSubclassProc,
                      kChildResizeSubclassId, 0);
  }

  // Extend DWM frame by 1px for crisp drop shadow & Windows 11 rounded corners.
  HWND hwnd = GetHandle();
  MARGINS margins = {0, 0, 1, 0};
  DwmExtendFrameIntoClientArea(hwnd, &margins);
  SetWindowPos(hwnd, nullptr, 0, 0, 0, 0,
               SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER |
                   SWP_NOOWNERZORDER);

  if (show_tray_icon_ || close_to_tray_ || minimize_to_tray_) {
    EnsureTrayIcon(hwnd);
  }

  window_channel_ =
      std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
          flutter_controller_->engine()->messenger(), "opencontrol/window",
          &flutter::StandardMethodCodec::GetInstance());

  window_channel_->SetMethodCallHandler(
      [this, hwnd](
          const flutter::MethodCall<flutter::EncodableValue>& call,
          std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>>
              result) {
        const std::string& method = call.method_name();
        if (method == "startDrag") {
          ReleaseCapture();
          SendMessage(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, 0);
          result->Success();
        } else if (method == "minimize") {
          if (minimize_to_tray_) {
            HideToTray(hwnd);
          } else {
            ShowWindow(hwnd, SW_MINIMIZE);
          }
          result->Success();
        } else if (method == "hideToTray") {
          HideToTray(hwnd);
          result->Success();
        } else if (method == "toggleMaximize") {
          if (IsZoomed(hwnd)) {
            ShowWindow(hwnd, SW_RESTORE);
            result->Success(flutter::EncodableValue(false));
          } else {
            ShowWindow(hwnd, SW_MAXIMIZE);
            result->Success(flutter::EncodableValue(true));
          }
        } else if (method == "isMaximized") {
          result->Success(flutter::EncodableValue(IsZoomed(hwnd) != 0));
        } else if (method == "close") {
          PostMessage(hwnd, WM_CLOSE, 0, 0);
          result->Success();
        } else if (method == "quit") {
          force_quit_ = true;
          RemoveTrayIcon();
          PostMessage(hwnd, WM_CLOSE, 0, 0);
          result->Success();
        } else if (method == "setTrayOptions") {
          if (const auto* map =
                  std::get_if<flutter::EncodableMap>(call.arguments())) {
            auto get_bool = [map](const char* key, bool fallback) -> bool {
              auto it = map->find(flutter::EncodableValue(key));
              if (it != map->end()) {
                if (const auto* v = std::get_if<bool>(&it->second)) {
                  return *v;
                }
              }
              return fallback;
            };
            close_to_tray_ = get_bool("closeToTray", close_to_tray_);
            minimize_to_tray_ = get_bool("minimizeToTray", minimize_to_tray_);
            show_tray_icon_ = get_bool("showTrayIcon", show_tray_icon_);
          }
          if (show_tray_icon_ || close_to_tray_ || minimize_to_tray_) {
            EnsureTrayIcon(hwnd);
          } else {
            RemoveTrayIcon();
          }
          result->Success();
        } else if (method == "launchElevated") {
          std::string path_utf8;
          std::string args_utf8;
          std::string dir_utf8;
          if (const auto* map =
                  std::get_if<flutter::EncodableMap>(call.arguments())) {
            auto get_str = [map](const char* key) -> std::string {
              auto it = map->find(flutter::EncodableValue(key));
              if (it != map->end()) {
                if (const auto* v = std::get_if<std::string>(&it->second)) {
                  return *v;
                }
              }
              return {};
            };
            path_utf8 = get_str("path");
            args_utf8 = get_str("args");
            dir_utf8 = get_str("workingDir");
          }
          if (path_utf8.empty()) {
            result->Success(flutter::EncodableValue(false));
            return;
          }
          auto to_wide = [](const std::string& s) -> std::wstring {
            if (s.empty()) return {};
            const int len = MultiByteToWideChar(
                CP_UTF8, 0, s.c_str(), static_cast<int>(s.size()), nullptr, 0);
            if (len <= 0) return {};
            std::wstring w(static_cast<size_t>(len), L'\0');
            MultiByteToWideChar(CP_UTF8, 0, s.c_str(),
                                static_cast<int>(s.size()), w.data(), len);
            return w;
          };
          const std::wstring w_path = to_wide(path_utf8);
          const std::wstring w_args = to_wide(args_utf8);
          const std::wstring w_dir = to_wide(dir_utf8);
          const HINSTANCE res = ShellExecuteW(
              hwnd, L"runas", w_path.c_str(),
              w_args.empty() ? nullptr : w_args.c_str(),
              w_dir.empty() ? nullptr : w_dir.c_str(), SW_HIDE);
          result->Success(flutter::EncodableValue(
              reinterpret_cast<INT_PTR>(res) > 32));
        } else {
          result->NotImplemented();
        }
      });

  flutter_controller_->engine()->SetNextFrameCallback([&]() {
    this->Show();
  });

  // Flutter can complete the first frame before the "show window" callback is
  // registered. The following call ensures a frame is pending to ensure the
  // window is shown. It is a no-op if the first frame hasn't completed yet.
  flutter_controller_->ForceRedraw();

  return true;
}

void FlutterWindow::OnDestroy() {
  RemoveTrayIcon();
  if (child_hwnd_ != nullptr) {
    RemoveWindowSubclass(child_hwnd_, ChildResizeSubclassProc,
                         kChildResizeSubclassId);
    child_hwnd_ = nullptr;
  }
  window_channel_ = nullptr;
  if (flutter_controller_) {
    flutter_controller_ = nullptr;
  }

  Win32Window::OnDestroy();
}

LRESULT
FlutterWindow::MessageHandler(HWND hwnd, UINT const message,
                              WPARAM const wparam,
                              LPARAM const lparam) noexcept {
  // Give Flutter, including plugins, an opportunity to handle window messages.
  if (flutter_controller_) {
    std::optional<LRESULT> result =
        flutter_controller_->HandleTopLevelWindowProc(hwnd, message, wparam,
                                                      lparam);
    if (result) {
      return *result;
    }
  }

  switch (message) {
    case kWmTrayIcon: {
      if (lparam == WM_LBUTTONUP || lparam == WM_LBUTTONDBLCLK) {
        ShowFromTray(hwnd);
      } else if (lparam == WM_RBUTTONUP || lparam == WM_CONTEXTMENU) {
        ShowTrayContextMenu(hwnd);
      }
      return 0;
    }
    case WM_COMMAND: {
      const UINT cmd = LOWORD(wparam);
      if (cmd == kTrayMenuOpen) {
        ShowFromTray(hwnd);
        return 0;
      } else if (cmd == kTrayMenuQuit) {
        force_quit_ = true;
        RemoveTrayIcon();
        PostMessage(hwnd, WM_CLOSE, 0, 0);
        return 0;
      }
      break;
    }
    case WM_SYSCOMMAND: {
      if ((wparam & 0xFFF0) == SC_MINIMIZE && minimize_to_tray_) {
        HideToTray(hwnd);
        return 0;
      }
      break;
    }
    case WM_CLOSE: {
      if (!force_quit_ && close_to_tray_) {
        HideToTray(hwnd);
        return 0;
      }
      break;
    }
    case WM_NCCALCSIZE: {
      if (wparam == TRUE) {
        if (IsZoomed(hwnd)) {
          auto* params = reinterpret_cast<NCCALCSIZE_PARAMS*>(lparam);
          const int border_x =
              GetSystemMetrics(SM_CXSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER);
          const int border_y =
              GetSystemMetrics(SM_CYSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER);
          params->rgrc[0].left += border_x;
          params->rgrc[0].top += border_y;
          params->rgrc[0].right -= border_x;
          params->rgrc[0].bottom -= border_y;
        }
        return 0;
      }
      break;
    }
    case WM_NCHITTEST: {
      const int x = GET_X_LPARAM(lparam);
      const int y = GET_Y_LPARAM(lparam);
      RECT rc{};
      if (!IsZoomed(hwnd) && GetWindowRect(hwnd, &rc)) {
        const int border = GetResizeBorderPx(hwnd);
        const bool left = x >= rc.left && x < rc.left + border;
        const bool right = x < rc.right && x >= rc.right - border;
        const bool top = y >= rc.top && y < rc.top + border;
        const bool bottom = y < rc.bottom && y >= rc.bottom - border;

        if (top && left) return HTTOPLEFT;
        if (top && right) return HTTOPRIGHT;
        if (bottom && left) return HTBOTTOMLEFT;
        if (bottom && right) return HTBOTTOMRIGHT;
        if (left) return HTLEFT;
        if (right) return HTRIGHT;
        if (top) return HTTOP;
        if (bottom) return HTBOTTOM;
      }
      if (IsPointInMaxButton(hwnd, POINT{x, y})) {
        return HTMAXBUTTON;
      }
      break;
    }
    case WM_NCMOUSEMOVE: {
      const bool on_max = (wparam == HTMAXBUTTON);
      SetMaxButtonHovered(on_max);
      if (on_max) {
        TRACKMOUSEEVENT tme{};
        tme.cbSize = sizeof(tme);
        tme.dwFlags = TME_NONCLIENT | TME_LEAVE;
        tme.hwndTrack = hwnd;
        TrackMouseEvent(&tme);
      }
      break;
    }
    case WM_NCMOUSELEAVE:
      SetMaxButtonHovered(false);
      break;
    case WM_NCLBUTTONDOWN:
      if (wparam == HTMAXBUTTON) {
        return 0;
      }
      break;
    case WM_NCLBUTTONUP:
      if (wparam == HTMAXBUTTON) {
        ShowWindow(hwnd, IsZoomed(hwnd) ? SW_RESTORE : SW_MAXIMIZE);
        return 0;
      }
      break;
    case WM_SIZE: {
      const bool maximized = IsZoomed(hwnd) != 0;
      if (maximized != last_maximized_) {
        last_maximized_ = maximized;
        if (window_channel_) {
          window_channel_->InvokeMethod(
              "onWindowStateChanged",
              std::make_unique<flutter::EncodableValue>(maximized));
        }
      }
      break;
    }
    case WM_GETMINMAXINFO: {
      auto* info = reinterpret_cast<MINMAXINFO*>(lparam);
      UINT dpi = FlutterDesktopGetDpiForHWND(hwnd);
      if (dpi == 0) {
        dpi = 96;
      }
      info->ptMinTrackSize.x = MulDiv(960, static_cast<int>(dpi), 96);
      info->ptMinTrackSize.y = MulDiv(620, static_cast<int>(dpi), 96);
      return 0;
    }
    case WM_ERASEBKGND:
      return 1;
    case WM_FONTCHANGE:
      flutter_controller_->engine()->ReloadSystemFonts();
      break;
  }

  return Win32Window::MessageHandler(hwnd, message, wparam, lparam);
}
