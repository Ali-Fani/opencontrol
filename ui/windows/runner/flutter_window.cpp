#include "flutter_window.h"

#include <dwmapi.h>
#include <flutter/standard_method_codec.h>

#include <cwchar>
#include <optional>

#include "flutter/generated_plugin_registrant.h"
#include "resource.h"

namespace {
constexpr UINT kWmTrayIcon = WM_APP + 101;
constexpr UINT kTrayIconId = 1;
constexpr UINT kTrayMenuOpen = 40101;
constexpr UINT kTrayMenuQuit = 40102;
}  // namespace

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
  SetChildContent(flutter_controller_->view()->GetNativeWindow());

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
    case WM_GETMINMAXINFO: {
      auto* info = reinterpret_cast<MINMAXINFO*>(lparam);
      info->ptMinTrackSize.x = 960;
      info->ptMinTrackSize.y = 620;
      return 0;
    }
    case WM_FONTCHANGE:
      flutter_controller_->engine()->ReloadSystemFonts();
      break;
  }

  return Win32Window::MessageHandler(hwnd, message, wparam, lparam);
}
