#ifndef RUNNER_FLUTTER_WINDOW_H_
#define RUNNER_FLUTTER_WINDOW_H_

#include <flutter/dart_project.h>
#include <flutter/encodable_value.h>
#include <flutter/flutter_view_controller.h>
#include <flutter/method_channel.h>

#include <memory>
#include <shellapi.h>

#include "win32_window.h"

// A window that does nothing but host a Flutter view.
class FlutterWindow : public Win32Window {
 public:
  // Creates a new FlutterWindow hosting a Flutter view running |project|.
  explicit FlutterWindow(const flutter::DartProject& project);
  virtual ~FlutterWindow();

 protected:
  // Win32Window:
  bool OnCreate() override;
  void OnDestroy() override;
  LRESULT MessageHandler(HWND window, UINT const message, WPARAM const wparam,
                         LPARAM const lparam) noexcept override;

 private:
  // The project to run.
  flutter::DartProject project_;

  // The Flutter instance hosted by this window.
  std::unique_ptr<flutter::FlutterViewController> flutter_controller_;

  // Native window control channel (custom titlebar drag, minimize, maximize, close).
  std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>>
      window_channel_;

  void EnsureTrayIcon(HWND hwnd);
  void RemoveTrayIcon();
  void ShowFromTray(HWND hwnd);
  void HideToTray(HWND hwnd);
  void ShowTrayContextMenu(HWND hwnd);
  void SetMaxButtonHovered(bool hovered);

  NOTIFYICONDATAW tray_data_{};
  HWND child_hwnd_ = nullptr;
  bool tray_added_ = false;
  bool close_to_tray_ = true;
  bool minimize_to_tray_ = false;
  bool show_tray_icon_ = true;
  bool force_quit_ = false;
  bool max_button_hovered_ = false;
  bool last_maximized_ = false;
};

#endif  // RUNNER_FLUTTER_WINDOW_H_
