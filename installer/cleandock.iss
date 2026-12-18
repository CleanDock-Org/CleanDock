; Custom branded, per-user installer and registered uninstaller.
#ifndef AppVersion
  #define AppVersion "0.5.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\x86_64-pc-windows-msvc\release\cleandock.exe"
#endif
#ifndef Repo
  #define Repo "Aidenthebest6789/CleanDock"
#endif

[Setup]
AppId={{B6C2E0E2-6D3B-4F61-9C2A-0C1EA4D0C001}
AppName=CleanDock
AppVersion={#AppVersion}
AppPublisher=CleanDock
#if Repo != ""
AppPublisherURL=https://github.com/{#Repo}
AppUpdatesURL=https://github.com/{#Repo}/releases
#endif
AppComments=Custom Windows dock and control center
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\CleanDock
DefaultGroupName=CleanDock
DisableProgramGroupPage=yes
DisableWelcomePage=no
UsePreviousAppDir=yes
UsePreviousTasks=yes
OutputDir=..\dist
OutputBaseFilename=CleanDock-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
; Maintenance is cooperative; never force-kill Explorer or the dock.
CloseApplications=no
RestartApplications=no
UninstallDisplayIcon={app}\cleandock.ico
UninstallDisplayName=CleanDock
SetupIconFile=cleandock.ico
WizardStyle=modern
WizardImageFile=wizard.bmp
WizardSmallImageFile=wizard-small.bmp

[Messages]
WelcomeLabel1=Welcome to CleanDock
WelcomeLabel2=Install or update your Windows dock.%n%nYour existing dock layout, pinned apps and preferences are kept. Setup only needs access to your own user account.
FinishedHeadingLabel=CleanDock is ready
FinishedLabel=CleanDock has been installed. You can launch it from the Start menu or select the option below.

[Tasks]
Name: "autostart"; Description: "Start CleanDock when I sign in"; GroupDescription: "Startup:"; Flags: unchecked
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
; Same verified payload, temporarily extracted for a safe upgrade/recovery check.
Source: "{#SourceExe}"; DestName: "clean-maintenance.exe"; Flags: dontcopy noencryption
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "cleandock.exe"; Flags: ignoreversion
Source: "cleandock.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\CleanDock"; Filename: "{app}\cleandock.exe"; IconFilename: "{app}\cleandock.ico"
Name: "{autoprograms}\Uninstall CleanDock"; Filename: "{uninstallexe}"
Name: "{autodesktop}\CleanDock"; Filename: "{app}\cleandock.exe"; IconFilename: "{app}\cleandock.ico"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "CleanDock"; ValueData: """{app}\cleandock.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\cleandock.exe"; Description: "Launch CleanDock"; Flags: nowait postinstall skipifsilent

[Code]
var
  RemovePreferences: Boolean;
  TasksInitialized: Boolean;

procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID = wpSelectTasks) and not TasksInitialized then
  begin
    TasksInitialized := True;
    // Preserve the setting last changed by the actual application.
    if RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'CleanDock') then
      WizardSelectTasks('autostart')
    else
      WizardSelectTasks('!autostart');
  end;
end;

function SafeMaintenance(const Exe: String): Boolean;
var
  ExitCode: Integer;
begin
  Result := False;
  if not FileExists(Exe) then
    Exit;
  if Exec(Exe, '--prepare-maintenance', '', SW_HIDE, ewWaitUntilTerminated, ExitCode) then
    Result := ExitCode = 0;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  try
    ExtractTemporaryFile('clean-maintenance.exe');
    if not SafeMaintenance(ExpandConstant('{tmp}\clean-maintenance.exe')) then
      Result := 'Close CleanDock using Quit CleanDock, then retry. Setup did not replace any files. If needed, restore the Windows taskbar first.';
  except
    Result := 'Unable to prepare CleanDock safely. No application files were replaced.';
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    if not WizardIsTaskSelected('autostart') then
      RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'CleanDock');
    if not WizardIsTaskSelected('desktopicon') then
      DeleteFile(ExpandConstant('{autodesktop}\CleanDock.lnk'));
  end;
end;

function InitializeUninstall: Boolean;
begin
  Result := False;
  RemovePreferences := False;
  if not UninstallSilent then
  begin
    if MsgBox('Remove CleanDock? The Windows taskbar will be restored before files are removed.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) <> IDYES then
      Exit;
    RemovePreferences := MsgBox('Also remove your saved dock settings and pinned apps? Choose No to keep them for a future installation.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
  end;
  if not SafeMaintenance(ExpandConstant('{app}\cleandock.exe')) then
  begin
    if not UninstallSilent then
      MsgBox('CleanDock could not safely restore the Windows taskbar. Quit CleanDock and retry uninstalling. No files have been removed.', mbError, MB_OK);
    Exit;
  end;
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    // Registry entry may have been enabled within the app, rather than setup.
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'CleanDock');
    if RemovePreferences then
    begin
      DeleteFile(ExpandConstant('{userappdata}\CleanDock\settings.toml'));
      DeleteFile(ExpandConstant('{userappdata}\CleanDock\settings.toml.tmp'));
      DeleteFile(ExpandConstant('{userappdata}\CleanDock\settings.toml.bad'));
    end;
  end;
end;
