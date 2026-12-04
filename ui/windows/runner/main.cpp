#include <flutter/dart_project.h>
#include <flutter/flutter_view_controller.h>
#include <windows.h>

#include <cctype>
#include <fstream>
#include <string>

#include "flutter_window.h"
#include "utils.h"

namespace {
bool ShouldDisableHardwareAcceleration(
    const std::vector<std::string>& args) {
  for (const auto& arg : args) {
    if (arg == "--software-rendering") {
      return true;
    }
  }

  wchar_t local_app_data[MAX_PATH] = {0};
  DWORD len = GetEnvironmentVariableW(L"LOCALAPPDATA", local_app_data, MAX_PATH);
  if (len == 0 || len >= MAX_PATH) {
    return false;
  }

  std::wstring settings_path =
      std::wstring(local_app_data) + L"\\OpenControl\\ui_settings.json";
  std::ifstream file(settings_path);
  if (!file.is_open()) {
    return false;
  }

  std::string content((std::istreambuf_iterator<char>(file)),
                      std::istreambuf_iterator<char>());
  const std::string key = "\"disable_hardware_acceleration\"";
  size_t pos = content.find(key);
  if (pos == std::string::npos) {
    return false;
  }
  pos = content.find(':', pos + key.size());
  if (pos == std::string::npos) {
    return false;
  }
  pos++;
  while (pos < content.size() &&
         std::isspace(static_cast<unsigned char>(content[pos]))) {
    pos++;
  }
  return content.compare(pos, 4, "true") == 0;
}
}  // namespace

int APIENTRY wWinMain(_In_ HINSTANCE instance, _In_opt_ HINSTANCE prev,
                      _In_ wchar_t *command_line, _In_ int show_command) {
  // Attach to console when present (e.g., 'flutter run') or create a
  // new console when running with a debugger.
  if (!::AttachConsole(ATTACH_PARENT_PROCESS) && ::IsDebuggerPresent()) {
    CreateAndAttachConsole();
  }

  // Initialize COM, so that it is available for use in the library and/or
  // plugins.
  ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  std::vector<std::string> command_line_arguments =
      GetCommandLineArguments();

  const bool software_rendering =
      ShouldDisableHardwareAcceleration(command_line_arguments);
  if (software_rendering) {
    ::SetEnvironmentVariableW(L"FLUTTER_ENGINE_SWITCHES", L"1");
    ::SetEnvironmentVariableW(L"FLUTTER_ENGINE_SWITCH_1",
                              L"enable-software-rendering");
  }

  flutter::DartProject project(L"data");
  if (!software_rendering) {
    project.set_gpu_preference(flutter::GpuPreference::LowPowerPreference);
  }

  project.set_dart_entrypoint_arguments(std::move(command_line_arguments));

  FlutterWindow window(project);
  Win32Window::Point origin(10, 10);
  Win32Window::Size size(1280, 720);
  if (!window.Create(L"opencontrol_ui", origin, size)) {
    return EXIT_FAILURE;
  }
  window.SetQuitOnClose(true);

  ::MSG msg;
  while (::GetMessage(&msg, nullptr, 0, 0)) {
    ::TranslateMessage(&msg);
    ::DispatchMessage(&msg);
  }

  ::CoUninitialize();
  return EXIT_SUCCESS;
}
