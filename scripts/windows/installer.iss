; Pi Pocket Desktop: per-user Windows installer (Inno Setup 6.3 or later).
; scripts/package-windows.ps1 compiles it from the staged release bundle:
;   ISCC /DAppVersion=0.1.0-alpha.1 /DNumericVersion=0.1.0.0 /DBundleDir=<bundle>
;        /DIconFile=<app.ico> /DMaxRelPath=<longest path in the bundle> /O<out dir> /F<name> installer.iss
; It installs to %LOCALAPPDATA%\Programs\Pi Pocket Desktop with no administrator prompt. The app
; finds node\node.exe and server\node_modules\pi-pocket beside pi-pocket-desktop.exe.

#ifndef AppVersion
  #error Define AppVersion (ISCC /DAppVersion=...)
#endif
#ifndef NumericVersion
  #error Define NumericVersion (ISCC /DNumericVersion=a.b.c.d)
#endif
#ifndef BundleDir
  #error Define BundleDir (ISCC /DBundleDir=...)
#endif
#ifndef IconFile
  #error Define IconFile (ISCC /DIconFile=...)
#endif
#ifndef MaxRelPath
  #error Define MaxRelPath (ISCC /DMaxRelPath=...)
#endif

#define AppName "Pi Pocket Desktop"
#define AppExe "pi-pocket-desktop.exe"
#define RepoUrl "https://github.com/TannerMidd/pi-pocket-desktop"

[Setup]
; The AppId must never change: Windows finds an earlier install (upgrade, uninstall) by it.
AppId={{378FD136-120E-4E49-83FB-048EC60821AF}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Pi Pocket Desktop contributors
AppPublisherURL={#RepoUrl}
AppSupportURL={#RepoUrl}/issues
AppUpdatesURL={#RepoUrl}/releases
VersionInfoVersion={#NumericVersion}
VersionInfoProductName={#AppName}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoDescription={#AppName} Setup
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\pi-pocket-desktop.ico
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
CloseApplications=force
RestartApplications=no
SetupLogging=yes
OutputDir=.
OutputBaseFilename=pi-pocket-desktop-windows-x64-setup

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[InstallDelete]
; An upgrade replaces the runtime: no file of an older server or Node.js stays.
Type: filesandordirs; Name: "{app}\node"
Type: filesandordirs; Name: "{app}\server"
Type: filesandordirs; Name: "{app}\assets"

[Files]
Source: "{#BundleDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#IconFile}"; DestDir: "{app}"; DestName: "pi-pocket-desktop.ico"; Flags: ignoreversion
Source: "stop-app.ps1"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{%USERPROFILE}"; IconFilename: "{app}\pi-pocket-desktop.ico"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{%USERPROFILE}"; IconFilename: "{app}\pi-pocket-desktop.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; WorkingDir: "{%USERPROFILE}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Files that the app or an npm update wrote after the install.
Type: filesandordirs; Name: "{app}\node"
Type: filesandordirs; Name: "{app}\server"
Type: dirifempty; Name: "{app}"

[Code]
const
  MaxPath = 259;

function PowerShellExe(): String;
begin
  Result := ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe');
end;

{ Runs stop-app.ps1 for the install folder. Mode is '-Check' (exit code 1: the app runs) or ''
  (close the app, then stop each process that runs from the folder). Returns the exit code, or -1. }
function RunStopScript(Script, AppDir, Mode: String): Integer;
var
  Code: Integer;
begin
  if not FileExists(Script) then
  begin
    Result := 0;
    exit;
  end;
  if Exec(PowerShellExe(), '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + Script +
      '" -AppDir "' + AppDir + '" ' + Mode, '', SW_HIDE, ewWaitUntilTerminated, Code) then
    Result := Code
  else
    Result := -1;
end;

{ Closes the app and the server that it started, when they run from AppDir. It asks first when
  Interactive. Returns False when the person cancels or a process does not stop. }
function StopApp(Script, AppDir: String; Interactive: Boolean): Boolean;
begin
  Result := True;
  if RunStopScript(Script, AppDir, '-Check') <> 1 then
    exit;
  if Interactive then
  begin
    if SuppressibleMsgBox('{#AppName} is running. Setup must close it and its local Pi Pocket server.' + #13#10#13#10 +
        'Select OK to close it now, or Cancel to stop.', mbConfirmation, MB_OKCANCEL, IDOK) <> IDOK then
    begin
      Result := False;
      exit;
    end;
  end;
  if RunStopScript(Script, AppDir, '') <> 0 then
  begin
    SuppressibleMsgBox('{#AppName} did not close. Close it, then try again.', mbError, MB_OK, IDOK);
    Result := False;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  AppDir: String;
begin
  Result := '';
  AppDir := ExpandConstant('{app}');
  { The deepest file of the bundled server must stay under the Windows path limit (260). }
  if Length(AppDir) + 1 + {#MaxRelPath} > MaxPath then
  begin
    Result := 'The install folder path is too long (' + IntToStr(Length(AppDir)) + ' characters). ' +
      'Use a folder path of at most ' + IntToStr(MaxPath - 1 - {#MaxRelPath}) + ' characters.';
    exit;
  end;
  if DirExists(AppDir) then
  begin
    ExtractTemporaryFile('stop-app.ps1');
    if not StopApp(ExpandConstant('{tmp}\stop-app.ps1'), AppDir, not WizardSilent()) then
      Result := '{#AppName} is still running. Close it, then run Setup again.';
  end;
end;

function InitializeUninstall(): Boolean;
var
  AppDir: String;
begin
  AppDir := ExpandConstant('{app}');
  Result := StopApp(AppDir + '\stop-app.ps1', AppDir, not UninstallSilent());
end;

{ The folders of the app's own settings and of the runtime that it can download. Never the Pi
  Pocket data folder (%USERPROFILE%\.pi-pocket): Pi Pocket and its server share it. }
function SettingsDir(): String;
begin
  Result := GetEnv('XDG_CONFIG_HOME');
  if Result = '' then
    Result := ExpandConstant('{userappdata}');
  Result := AddBackslash(Result) + 'pi-pocket-rune';
end;

function ManagedRuntimeDir(): String;
begin
  Result := GetEnv('XDG_DATA_HOME');
  if Result = '' then
    Result := AddBackslash(GetEnv('USERPROFILE')) + '.local\share';
  Result := AddBackslash(Result) + 'pi-pocket-desktop';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Settings, Runtime: String;
begin
  if (CurUninstallStep <> usPostUninstall) or UninstallSilent() then
    exit;
  Settings := SettingsDir();
  Runtime := ManagedRuntimeDir();
  if not DirExists(Settings) and not DirExists(Runtime) then
    exit;
  if MsgBox('Also delete the settings of {#AppName}?' + #13#10#13#10 +
      Settings + #13#10 + Runtime + #13#10#13#10 +
      'Your Pi Pocket data (sessions, sign-in, server settings) in ' +
      AddBackslash(GetEnv('USERPROFILE')) + '.pi-pocket is kept in both cases.',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
  begin
    DelTree(Settings, True, True, True);
    DelTree(Runtime, True, True, True);
  end;
end;
