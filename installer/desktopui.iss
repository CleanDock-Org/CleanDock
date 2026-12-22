; The normal build passes AppIcon from config/artwork.ini.
#ifndef AppIcon
#error "Set AppIcon from config/artwork.ini by running build.ps1 -Package."
#endif

[Setup]
AppId={{B6C2E0E2-6D3B-4F61-9C2A-0C1EA4D0C001}
AppName=DesktopUI
AppVersion={#AppVersion}
AppPublisher=DesktopUI

#if Repo != ""
AppPublisherURL=https://github.com/{#Repo}
AppUpdatesURL=https://github.com/{#Repo}/releases
#endif

AppComments=Custom Windows dock and control center
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\DesktopUI
DefaultGroupName=DesktopUI
DisableProgramGroupPage=yes
DisableWelcomePage=no
UsePreviousAppDir=yes
UsePreviousTasks=yes

OutputDir=..\dist
OutputBaseFilename=DesktopUI-Setup-{#AppVersion}

Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000

; Safe application maintenance
; Stable installer mutex coordinates with previous versions.
SetupMutex=Local\CleanDock.Installing
CloseApplications=no
RestartApplications=no

UninstallDisplayName=DesktopUI
UninstallDisplayIcon={app}\desktopui.exe

; Use custom icon only when available
#if FileExists(AppIcon)
SetupIconFile={#AppIcon}
#endif

; Use built-in wizard graphics
WizardStyle=modern

[Messages]
WelcomeLabel1=Welcome to DesktopUI
WelcomeLabel2=Install or update your Windows dock.%n%nYour existing dock layout, pinned apps and preferences are kept. Setup only needs access to your own user account.
FinishedHeadingLabel=DesktopUI is ready
FinishedLabel=DesktopUI has been installed. You can launch it from the Start menu or select the option below.

[Tasks]
Name: "autostart"; Description: "Start DesktopUI when I sign in"; GroupDescription: "Startup:"; Flags: unchecked
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
; Extract temporary executable for safe maintenance
Source: "{#SourceExe}"; DestName: "clean-maintenance.exe"; Flags: dontcopy noencryption

; Install main application
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "desktopui.exe"; Flags: ignoreversion

; Install custom icon if available
#if FileExists(AppIcon)
Source: "{#AppIcon}"; DestDir: "{app}"; DestName: "desktopui.ico"; Flags: ignoreversion
#endif

[Icons]
#if FileExists(AppIcon)
Name: "{autoprograms}\DesktopUI"; Filename: "{app}\desktopui.exe"; IconFilename: "{app}\desktopui.ico"
Name: "{autodesktop}\DesktopUI"; Filename: "{app}\desktopui.exe"; IconFilename: "{app}\desktopui.ico"; Tasks: desktopicon
#else
Name: "{autoprograms}\DesktopUI"; Filename: "{app}\desktopui.exe"
Name: "{autodesktop}\DesktopUI"; Filename: "{app}\desktopui.exe"; Tasks: desktopicon
#endif

Name: "{autoprograms}\Uninstall DesktopUI"; Filename: "{uninstallexe}"

[Run]
Filename: "{app}\desktopui.exe"; Parameters: "--wait-for-instance"; Description: "Launch DesktopUI"; Flags: nowait postinstall skipifsilent
Filename: "{app}\desktopui.exe"; Parameters: "--wait-for-instance"; Flags: nowait skipifnotsilent

[Code]
var
  RemovePreferences: Boolean;
  TasksInitialized: Boolean;

procedure ExtractMaintenance;
begin
  if not FileExists(ExpandConstant('{tmp}\clean-maintenance.exe')) then
    ExtractTemporaryFile('clean-maintenance.exe');
end;

function StartupEnabled: Boolean;
var
  ExitCode: Integer;
begin
  Result := False;
  try
    ExtractMaintenance;
    if Exec(ExpandConstant('{tmp}\clean-maintenance.exe'), '--startup-enabled', '', SW_HIDE,
       ewWaitUntilTerminated, ExitCode) then
      Result := ExitCode = 0;
  except
    Log('Could not verify the existing startup preference.');
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID = wpSelectTasks) and not TasksInitialized then
  begin
    TasksInitialized := True;
    if StartupEnabled then
      WizardSelectTasks('autostart')
    else
      WizardSelectTasks('!autostart');
  end;
end;

function ConfigureStartup(Enabled: Boolean): Boolean;
var
  ExitCode: Integer;
  Argument: String;
begin
  if Enabled then
    Argument := '--enable-startup'
  else
    Argument := '--disable-startup';
  Result := False;
  if Exec(ExpandConstant('{app}\desktopui.exe'), Argument, '', SW_HIDE,
      ewWaitUntilTerminated, ExitCode) then
    Result := ExitCode = 0;
end;

function SafeMaintenance(const Exe: String): Boolean;
var
  ExitCode: Integer;
begin
  Result := False;

  if not FileExists(Exe) then
    Exit;

  if Exec(
    Exe,
    '--prepare-maintenance',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ExitCode
  ) then
    Result := ExitCode = 0;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';

  try
    ExtractMaintenance;

    if not SafeMaintenance(
      ExpandConstant('{tmp}\clean-maintenance.exe')
    ) then
      Result :=
        'Close DesktopUI using Quit DesktopUI, then retry. ' +
        'Setup did not replace any files. ' +
        'If needed, restore the Windows taskbar first.';
  except
    Result :=
      'Unable to prepare DesktopUI safely. ' +
      'No application files were replaced.';
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  ExitCode: Integer;
  StartupReady: Boolean;
begin
  if CurStep = ssPostInstall then
  begin
    // Silent upgrades migrate existing enabled tasks without enabling a
    // Windows-disabled task or an unverified legacy Run entry.
    StartupReady := False;
    if WizardSilent then
    begin
      if Exec(ExpandConstant('{app}\desktopui.exe'), '--refresh-startup', '', SW_HIDE,
          ewWaitUntilTerminated, ExitCode) then
        StartupReady := ExitCode = 0;
      if not StartupReady then
        Log('Could not migrate the DesktopUI logon task.');
    end
    else
    begin
      StartupReady := ConfigureStartup(WizardIsTaskSelected('autostart'));
      if not StartupReady then
        MsgBox('DesktopUI was installed, but Windows rejected the startup registration. Check the startup setting inside DesktopUI.', mbInformation, MB_OK);
    end;

    // The previous engine's install identity is preserved. Remove only the
    // known old shortcuts/executable after the new installation is successful.
    if StartupReady and FileExists(ExpandConstant('{app}\cleandock.exe')) then
    begin
      DeleteFile(ExpandConstant('{autoprograms}\CleanDock.lnk'));
      DeleteFile(ExpandConstant('{autoprograms}\Uninstall CleanDock.lnk'));
      DeleteFile(ExpandConstant('{autodesktop}\CleanDock.lnk'));
      if not DeleteFile(ExpandConstant('{app}\cleandock.exe')) then
        Log('The former executable could not be removed; close it and retry.');
      DeleteFile(ExpandConstant('{app}\cleandock.ico'));
    end;

    if StartupReady and FileExists(ExpandConstant('{app}\oneui.exe')) then
    begin
      DeleteFile(ExpandConstant('{autoprograms}\OneUI.lnk'));
      DeleteFile(ExpandConstant('{autoprograms}\Uninstall OneUI.lnk'));
      DeleteFile(ExpandConstant('{autodesktop}\OneUI.lnk'));
      if not DeleteFile(ExpandConstant('{app}\oneui.exe')) then
        Log('The former executable could not be removed; close it and retry.');
      DeleteFile(ExpandConstant('{app}\oneui.ico'));
    end;

    if not WizardSilent and not WizardIsTaskSelected('desktopicon') then
      DeleteFile(ExpandConstant('{autodesktop}\DesktopUI.lnk'));
  end;
end;

function InitializeUninstall: Boolean;
begin
  Result := False;
  RemovePreferences := False;

  if not UninstallSilent then
  begin
    if MsgBox(
      'Remove DesktopUI? The Windows taskbar will be restored before files are removed.',
      mbConfirmation,
      MB_YESNO or MB_DEFBUTTON2
    ) <> IDYES then
      Exit;

    RemovePreferences := MsgBox(
      'Also remove your saved dock settings and pinned apps? Choose No to keep them for a future installation.',
      mbConfirmation,
      MB_YESNO or MB_DEFBUTTON2
    ) = IDYES;
  end;

  if not SafeMaintenance(
    ExpandConstant('{app}\desktopui.exe')
  ) then
  begin
    if not UninstallSilent then
      MsgBox(
        'DesktopUI could not safely restore the Windows taskbar. ' +
        'Quit DesktopUI and retry uninstalling. No files have been removed.',
        mbError,
        MB_OK
      );

    Exit;
  end;

  if not ConfigureStartup(False) then
  begin
    if not UninstallSilent then
      MsgBox('DesktopUI could not remove its startup registration. Try disabling startup in DesktopUI before uninstalling.', mbError, MB_OK);
    Exit;
  end;
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    // Remove startup entry.
    RegDeleteValue(
      HKCU,
      'Software\Microsoft\Windows\CurrentVersion\Run',
      'DesktopUI'
    );
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'OneUI');
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'CleanDock');

    // Only remove preferences when explicitly requested.
    if RemovePreferences then
    begin
      DeleteFile(ExpandConstant('{userappdata}\DesktopUI\settings.toml'));
      DeleteFile(ExpandConstant('{userappdata}\DesktopUI\settings.toml.tmp'));
      DeleteFile(ExpandConstant('{userappdata}\DesktopUI\settings.toml.bad'));
      DeleteFile(ExpandConstant('{userappdata}\OneUI\settings.toml'));
      DeleteFile(ExpandConstant('{userappdata}\OneUI\settings.toml.tmp'));
      DeleteFile(ExpandConstant('{userappdata}\OneUI\settings.toml.bad'));
      DeleteFile(ExpandConstant('{userappdata}\CleanDock\settings.toml'));
      DeleteFile(ExpandConstant('{userappdata}\CleanDock\settings.toml.tmp'));
      DeleteFile(ExpandConstant('{userappdata}\CleanDock\settings.toml.bad'));
    end;
  end;
end;