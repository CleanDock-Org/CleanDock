; Inno Setup script. Build: iscc /DAppVersion=0.1.0 /DSourceExe=..\target\x86_64-pc-windows-msvc\release\cleandock.exe installer\cleandock.iss
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\release\cleandock.exe"
#endif

[Setup]
AppId={{B6C2E0E2-6D3B-4F61-9C2A-0C1EA4D0C001}
AppName=CleanDock
AppVersion={#AppVersion}
AppPublisher=CleanDock
; Per-user install: no admin prompt, and the built-in updater can replace the exe in place.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\CleanDock
DefaultGroupName=CleanDock
DisableProgramGroupPage=yes
OutputDir=..\dist
OutputBaseFilename=CleanDock-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=force
UninstallDisplayIcon={app}\cleandock.exe
WizardStyle=modern

[Tasks]
Name: "autostart"; Description: "Start CleanDock when I sign in to Windows"; Flags: checkedonce

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\CleanDock"; Filename: "{app}\cleandock.exe"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "CleanDock"; ValueData: """{app}\cleandock.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\cleandock.exe"; Description: "Launch CleanDock"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Make sure the Windows taskbar isn't left auto-hidden if CleanDock was in replacement mode.
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM cleandock.exe"; Flags: runhidden; RunOnceId: "KillDock"
Filename: "{app}\cleandock.exe"; Parameters: "--restore-taskbar"; Flags: runhidden; RunOnceId: "RestoreTaskbar"
