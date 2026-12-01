#ifndef AppVersion
  #define AppVersion "0.3.0"
#endif

[Setup]
AppId={{8D4F6E2A-9B31-4C5E-A712-9F3C4E120A99}
AppName=OpenControl
AppVersion={#AppVersion}
AppVerName=OpenControl {#AppVersion}
AppPublisher=OpenControl Contributors
AppPublisherURL=https://github.com/Ali-Fani/opencontrol
AppSupportURL=https://github.com/Ali-Fani/opencontrol/issues
AppUpdatesURL=https://github.com/Ali-Fani/opencontrol/releases
DefaultDirName={autopf}\OpenControl
DefaultGroupName=OpenControl
AllowNoIcons=yes
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=OpenControl-Setup-v{#AppVersion}-x64
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
CloseApplications=yes
RestartApplications=yes
SetupIconFile=..\ui\windows\runner\resources\app_icon.ico
UninstallDisplayIcon={app}\opencontrol_ui.exe

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "startup"; Description: "Start OpenControl automatically when Windows starts"; GroupDescription: "Startup:"

[Files]
Source: "..\dist\stage\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\OpenControl"; Filename: "{app}\opencontrol_ui.exe"
Name: "{group}\Uninstall OpenControl"; Filename: "{uninstallexe}"
Name: "{autodesktop}\OpenControl"; Filename: "{app}\opencontrol_ui.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "OpenControl"; ValueData: """{app}\opencontrol_ui.exe"" --minimized"; Flags: uninsdeletevalue; Tasks: startup
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "OpenControlService"; ValueData: """{app}\opencontrol-service.exe"""; Flags: uninsdeletevalue; Tasks: startup

[Run]
Filename: "{app}\opencontrol_ui.exe"; Description: "{cm:LaunchProgram,OpenControl}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\opencontrol_ui.exe"; Flags: nowait skipifnotsilent

[Code]
procedure StopRunningOpenControl();
var
  ResultCode: Integer;
begin
  Exec('taskkill.exe', '/F /IM opencontrol_ui.exe /T', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec('taskkill.exe', '/F /IM opencontrol-service.exe /T', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(350);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningOpenControl();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  StopRunningOpenControl();
  Result := True;
end;
