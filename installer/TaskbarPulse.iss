#define AppVersion "0.1.0"
#define Exe "taskbar-pulse.exe"

[Setup]
AppId={{E4CFA975-9D74-4362-B63C-F00DF4D59C21}
AppName=Taskbar Pulse
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\Taskbar Pulse
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0.17763
SetupIconFile=..\assets\taskbar-music.ico
UninstallDisplayIcon={app}\{#Exe}
OutputDir=..\dist
OutputBaseFilename=TaskbarPulse-Setup-{#AppVersion}-x64
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "autostart"; Description: "Start Taskbar Pulse when I sign in"; GroupDescription: "Startup"

[Files]
Source: "..\target\x86_64-pc-windows-msvc\release\{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\NETSPEED-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\TASKBAR-MUSIC-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Taskbar Pulse Settings"; Filename: "{app}\{#Exe}"; Parameters: "--settings"
Name: "{autoprograms}\Taskbar Pulse Statistics"; Filename: "{app}\{#Exe}"; Parameters: "--stats"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "TaskbarMediaNetSpeed"; ValueData: """{app}\{#Exe}"" --startup"; Tasks: autostart; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "TaskbarMediaNetSpeed"; Tasks: not autostart; Flags: deletevalue uninsdeletevalue

[Run]
Filename: "{app}\{#Exe}"; Parameters: "--startup"; Description: "Launch Taskbar Pulse"; Flags: nowait postinstall skipifsilent

[Code]
const
  WidgetMutex = 'TaskbarMediaNetSpeed.SingleInstance';

function CloseWidget(): Boolean;
var
  ResultCode, Attempt: Integer;
  ExePath: String;
begin
  ExePath := ExpandConstant('{app}\{#Exe}');
  if CheckForMutexes(WidgetMutex) and FileExists(ExePath) then
  begin
    Exec(ExePath, '--exit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    for Attempt := 1 to 25 do
    begin
      if not CheckForMutexes(WidgetMutex) then
        Break;
      Sleep(100);
    end;
  end;
  Result := not CheckForMutexes(WidgetMutex);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not CloseWidget() then
    Result := 'Exit Taskbar Pulse from the widget menu or close its portable copy before continuing.';
end;

function InitializeUninstall(): Boolean;
begin
  Result := CloseWidget();
  if not Result then
    MsgBox('Exit Taskbar Pulse from the widget menu before uninstalling.', mbInformation, MB_OK);
end;

procedure InitializeWizard();
begin
  if RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{E4CFA975-9D74-4362-B63C-F00DF4D59C21}_is1') then
  begin
    if RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'TaskbarMediaNetSpeed') then
      WizardSelectTasks('autostart')
    else
      WizardSelectTasks('!autostart');
  end;
end;
