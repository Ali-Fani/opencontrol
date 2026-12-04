#ifndef AppVersion
  #define AppVersion "0.6.0"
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
Name: "{group}\OpenControl Lite"; Filename: "{app}\opencontrol-lite.exe"
Name: "{group}\Uninstall OpenControl"; Filename: "{uninstallexe}"
Name: "{autodesktop}\OpenControl"; Filename: "{app}\opencontrol_ui.exe"; Tasks: desktopicon
Name: "{autodesktop}\OpenControl Lite"; Filename: "{app}\opencontrol-lite.exe"; Tasks: desktopicon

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
  PsCmd: String;
begin
  // Ask any running service (including an elevated Admin instance) to exit
  // cleanly over localhost HTTP first, because non-elevated taskkill cannot
  // terminate an elevated process (UAC access denied).
  PsCmd := '-NoProfile -NonInteractive -WindowStyle Hidden -Command "' +
    '$p = Get-Process -Name ''opencontrol-service'' -ErrorAction SilentlyContinue; ' +
    'if ($p) { ' +
      'foreach ($dir in @($env:LOCALAPPDATA, $env:ProgramData)) { ' +
        'if (-not $dir) { continue }; ' +
        '$tf = Join-Path $dir ''OpenControl\auth.token''; ' +
        'if (Test-Path $tf) { ' +
          '$tok = (Get-Content -Raw -Path $tf).Trim(); ' +
          'if ($tok) { ' +
            'try { Invoke-RestMethod -Method Post -Uri ''http://127.0.0.1:47621/api/v1/service/shutdown'' -Headers @{ Authorization = (''Bearer '' + $tok) } -TimeoutSec 3 | Out-Null } catch {} ' +
          '} ' +
        '} ' +
      '}; ' +
      'for ($i = 0; $i -lt 20; $i++) { ' +
        'Start-Sleep -Milliseconds 150; ' +
        'if (-not (Get-Process -Name ''opencontrol-service'' -ErrorAction SilentlyContinue)) { break } ' +
      '} ' +
    '}"';
  Exec('powershell.exe', PsCmd, '', SW_HIDE, ewWaitUntilTerminated, ResultCode);

  Exec('taskkill.exe', '/F /IM opencontrol_ui.exe /T', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec('taskkill.exe', '/F /IM opencontrol-lite.exe /T', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec('taskkill.exe', '/F /IM opencontrol-service.exe /T', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(400);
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
