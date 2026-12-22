; The normal build passes AppIcon from config/artwork.ini.
#ifndef AppIcon
#error "Set AppIcon from config/artwork.ini by running build.ps1 -Package."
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

; Safe application maintenance
CloseApplications=no
RestartApplications=no

UninstallDisplayName=CleanDock
UninstallDisplayIcon={app}\cleandock.exe

; Use custom icon only when available
#if FileExists(AppIcon)
SetupIconFile={#AppIcon}
#endif

; Use built-in wizard graphics
WizardStyle=modern

[Messages]
WelcomeLabel1=Welcome to CleanDock
WelcomeLabel2=Install or update your Windows dock.%n%nYour existing dock layout, pinned apps and preferences are kept. Setup only needs access to your own user account.
FinishedHeadingLabel=CleanDock is ready
FinishedLabel=CleanDock has been installed. You can launch it from the Start menu or select the option below.

[Tasks]
Name: "autostart"; Description: "Start CleanDock when I sign in"; GroupDescription: "Startup:"; Flags: unchecked
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
; Extract temporary executable for safe maintenance
Source: "{#SourceExe}"; DestName: "clean-maintenance.exe"; Flags: dontcopy noencryption

; Install main application
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "cleandock.exe"; Flags: ignoreversion

; Install custom icon if available
#if FileExists(AppIcon)
Source: "{#AppIcon}"; DestDir: "{app}"; DestName: "cleandock.ico"; Flags: ignoreversion
#endif

[Icons]
#if FileExists(AppIcon)
Name: "{autoprograms}\CleanDock"; Filename: "{app}\cleandock.exe"; IconFilename: "{app}\cleandock.ico"
Name: "{autodesktop}\CleanDock"; Filename: "{app}\cleandock.exe"; IconFilename: "{app}\cleandock.ico"; Tasks: desktopicon
#else
Name: "{autoprograms}\CleanDock"; Filename: "{app}\cleandock.exe"
Name: "{autodesktop}\CleanDock"; Filename: "{app}\cleandock.exe"; Tasks: desktopicon
#endif

Name: "{autoprograms}\Uninstall CleanDock"; Filename: "{uninstallexe}"

[Run]
Filename: "{app}\cleandock.exe"; Description: "Launch CleanDock"; Flags: nowait postinstall skipifsilent
Filename: "{app}\cleandock.exe"; Flags: nowait skipifnotsilent

[Code]
var
  RemovePreferences: Boolean;
  TasksInitialized: Boolean;

function StartupEnabled: Boolean;
begin
  Result := FileExists(ExpandConstant('{userappdata}\CleanDock\startup-task.txt')) or
    RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'CleanDock');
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
  if Exec(ExpandConstant('{app}\cleandock.exe'), Argument, '', SW_HIDE,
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
    ExtractTemporaryFile('clean-maintenance.exe');

    if not SafeMaintenance(
      ExpandConstant('{tmp}\clean-maintenance.exe')
    ) then
      Result :=
        'Close CleanDock using Quit CleanDock, then retry. ' +
        'Setup did not replace any files. ' +
        'If needed, restore the Windows taskbar first.';
  except
    Result :=
      'Unable to prepare CleanDock safely. ' +
      'No application files were replaced.';
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    // Silent updates preserve the user's existing startup preference.
    if WizardSilent then
    begin
      if StartupEnabled and not ConfigureStartup(True) then
        Log('Could not refresh CleanDock logon task.');
    end
    else if not ConfigureStartup(WizardIsTaskSelected('autostart')) then
      MsgBox('CleanDock was installed, but Windows rejected the startup registration. Check the startup setting inside CleanDock.', mbInformation, MB_OK);

    if not WizardSilent and not WizardIsTaskSelected('desktopicon') then
      DeleteFile(
        ExpandConstant('{autodesktop}\CleanDock.lnk')
      );
  end;
end;

function InitializeUninstall: Boolean;
begin
  Result := False;
  RemovePreferences := False;

  if not UninstallSilent then
  begin
    if MsgBox(
      'Remove CleanDock? The Windows taskbar will be restored before files are removed.',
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
    ExpandConstant('{app}\cleandock.exe')
  ) then
  begin
    if not UninstallSilent then
      MsgBox(
        'CleanDock could not safely restore the Windows taskbar. ' +
        'Quit CleanDock and retry uninstalling. No files have been removed.',
        mbError,
        MB_OK
      );

    Exit;
  end;

  if not ConfigureStartup(False) then
  begin
    if not UninstallSilent then
      MsgBox('CleanDock could not remove its startup registration. Try disabling startup in CleanDock before uninstalling.', mbError, MB_OK);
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
      'CleanDock'
    );

    // Only remove preferences when explicitly requested.
    if RemovePreferences then
    begin
      DeleteFile(
        ExpandConstant('{userappdata}\CleanDock\settings.toml')
      );

      DeleteFile(
        ExpandConstant('{userappdata}\CleanDock\settings.toml.tmp')
      );

      DeleteFile(
        ExpandConstant('{userappdata}\CleanDock\settings.toml.bad')
      );
    end;
  end;
end;