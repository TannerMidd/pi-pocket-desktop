; Pi Pocket Desktop's Windows installer (Inno Setup 7), for the current user only, without admin rights. It installs
; the release bundle as it is: pi-pocket-desktop.exe, a portable Node.js in {app}\node, and the pi-pocket server in
; {app}\server (an npm prefix). The app finds node\node.exe and server\node_modules\pi-pocket beside its .exe.
; The structure follows Pi Pocket's own packaging/windows/pi-pocket.iss. The two products install side by side: each
; has its own AppId, folder, Start menu entry, and uninstall entry.
; scripts/package-windows.ps1 compiles it:
;   ISCC /DAppVersion=0.1.0-alpha.1 /DNumericVersion=0.1.0.0 /DBundleDir=<staged bundle> /DMaxRelPath=<n>
;        /DOutputDir=<folder> /DOutputName=<name without .exe> installer.iss
; pi-pocket-desktop.ico is assets/pi-pocket-desktop.svg at 16 to 128 px as bitmaps and 256 px as a PNG
; (scripts/windows/make-icon.py). crates/pp-desktop/build.rs links the same file into the .exe as icon 1.

#ifndef AppVersion
  #error Define AppVersion, such as /DAppVersion=0.1.0-alpha.1
#endif
#ifndef NumericVersion
  #error Define NumericVersion, such as /DNumericVersion=0.1.0.0
#endif
#ifndef BundleDir
  #error Define BundleDir, the staged release bundle (pi-pocket-desktop.exe, node, server)
#endif
#ifndef MaxRelPath
  #error Define MaxRelPath, the length of the longest path in the bundle
#endif
#ifndef OutputDir
  #define OutputDir "out"
#endif
#ifndef OutputName
  #define OutputName "pi-pocket-desktop-windows-x64-setup"
#endif

[Setup]
; Never change the AppId, and never use Pi Pocket's ({6D3A0E52-...}): Windows finds an earlier install by it.
AppId={{378FD136-120E-4E49-83FB-048EC60821AF}
AppName=Pi Pocket Desktop
AppVersion={#AppVersion}
AppVerName=Pi Pocket Desktop {#AppVersion}
AppPublisher=Tanner Middleton
AppPublisherURL=https://github.com/TannerMidd/pi-pocket-desktop
AppSupportURL=https://github.com/TannerMidd/pi-pocket-desktop/issues
AppUpdatesURL=https://github.com/TannerMidd/pi-pocket-desktop/releases
VersionInfoVersion={#NumericVersion}
VersionInfoProductName=Pi Pocket Desktop
VersionInfoProductTextVersion={#AppVersion}
DefaultDirName={autopf}\Pi Pocket Desktop
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#OutputDir}
OutputBaseFilename={#OutputName}
SetupIconFile=pi-pocket-desktop.ico
UninstallDisplayIcon={app}\pi-pocket-desktop.ico
UninstallDisplayName=Pi Pocket Desktop
LicenseFile={#BundleDir}\LICENSE
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
SetupLogging=yes
; Setup stops a running Pi Pocket Desktop itself (StopApp below), with the user's yes.
CloseApplications=no

[Tasks]
Name: desktopicon; Description: "Create a desktop shortcut"; Flags: unchecked

[InstallDelete]
; An older Node.js or server must not leave files behind in the new one.
Type: filesandordirs; Name: "{app}\node"
Type: filesandordirs; Name: "{app}\server"
Type: filesandordirs; Name: "{app}\assets"

[Files]
Source: "{#BundleDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "pi-pocket-desktop.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "stop-app.ps1"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Pi Pocket Desktop"; Filename: "{app}\pi-pocket-desktop.exe"; WorkingDir: "{%USERPROFILE}"; IconFilename: "{app}\pi-pocket-desktop.ico"; Comment: "Open Pi Pocket Desktop"
Name: "{autodesktop}\Pi Pocket Desktop"; Filename: "{app}\pi-pocket-desktop.exe"; WorkingDir: "{%USERPROFILE}"; IconFilename: "{app}\pi-pocket-desktop.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\pi-pocket-desktop.exe"; WorkingDir: "{%USERPROFILE}"; Description: "Launch Pi Pocket Desktop"; Flags: postinstall nowait skipifsilent

[UninstallDelete]
; An npm update of the server can write files that Inno Setup does not know.
Type: filesandordirs; Name: "{app}\node"
Type: filesandordirs; Name: "{app}\server"
Type: dirifempty; Name: "{app}"

[Code]
const
  MaxPath = 259;

{ Setup runs its own copy from its temporary folder; the uninstaller the one in the install folder, which it deletes after. }
function RunStopScript(const Arguments: String): Integer;
var
  Script: String;
  Code, Index: Integer;
  Output: TExecOutput;
begin
  if IsUninstaller then
    Script := ExpandConstant('{app}\stop-app.ps1')
  else
  begin
    ExtractTemporaryFile('stop-app.ps1');
    Script := ExpandConstant('{tmp}\stop-app.ps1');
  end;

  if not ExecAndCaptureOutput(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File ' + AddQuotes(Script) + ' -App ' +
    AddQuotes(ExpandConstant('{app}')) + Arguments, '', SW_HIDE, ewWaitUntilTerminated, Code, Output) then
    Code := -1;

  for Index := 0 to GetArrayLength(Output.StdOut) - 1 do
    Log(Output.StdOut[Index]);

  for Index := 0 to GetArrayLength(Output.StdErr) - 1 do
    Log(Output.StdErr[Index]);

  Log('stop-app.ps1' + Arguments + ' exited with ' + IntToStr(Code));
  Result := Code;
end;

function AppRunning: Boolean;
begin
  Result := RunStopScript(' -Check') = 1;
end;

function StopApp: Boolean;
begin
  Result := RunStopScript('') = 0;
end;

{ A folder that Setup may install into: none yet, an empty one, or an earlier install. With /DIR= pointed at another
  folder, the deletes of node, server, and assets would hit files that are not the app's. }
function FolderIsSafe(const Folder: String): Boolean;
var
  Find: TFindRec;
  Found: Boolean;
begin
  Result := True;

  if not DirExists(Folder) or FileExists(AddBackslash(Folder) + 'unins000.dat') then
    exit;

  if FindFirst(AddBackslash(Folder) + '*', Find) then
  begin
    try
      Found := True;
      while Found and Result do
      begin
        if (Find.Name <> '.') and (Find.Name <> '..') then
          Result := False;
        Found := FindNext(Find);
      end;
    finally
      FindClose(Find);
    end;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Folder: String;
begin
  Result := '';
  Folder := ExpandConstant('{app}');

  { The deepest file of the bundled server must stay under the Windows path limit of 260 characters. }
  if Length(Folder) + 1 + {#MaxRelPath} > MaxPath then
  begin
    Result := 'The install folder path is too long (' + IntToStr(Length(Folder)) + ' characters). Choose a folder ' +
      'path of at most ' + IntToStr(MaxPath - 1 - {#MaxRelPath}) + ' characters.';
    exit;
  end;

  if not FolderIsSafe(Folder) then
  begin
    Result := Folder + ' is not empty and holds no Pi Pocket Desktop install. Choose an empty folder.';
    exit;
  end;

  if not AppRunning then
    exit;

  if SuppressibleMsgBox('Pi Pocket Desktop is running. Setup must close it and its local Pi Pocket server first.',
    mbConfirmation, MB_OKCANCEL, IDOK) <> IDOK then
  begin
    Result := 'Pi Pocket Desktop is still running. Close it, then run Setup again.';
    exit;
  end;

  if not StopApp then
    Result := 'Pi Pocket Desktop did not stop. Close it, then run Setup again.';
end;

{ The app's own settings, as default_prefs_path in pp-state finds them on Windows. }
function SettingsDir: String;
begin
  Result := GetEnv('XDG_CONFIG_HOME');
  if Result = '' then
    Result := ExpandConstant('{userappdata}');
  Result := AddBackslash(Result) + 'pi-pocket-rune';
end;

{ A Node.js or server that the app downloaded itself (managed_node_dir and managed_server_dir in pp-protocol). }
function ManagedRuntimeDir: String;
begin
  Result := GetEnv('XDG_DATA_HOME');
  if Result = '' then
    Result := ExpandConstant('{%USERPROFILE}\.local\share');
  Result := AddBackslash(Result) + 'pi-pocket-desktop';
end;

{ The Pi Pocket data folder (%USERPROFILE%\.pi-pocket) is never deleted here: Pi Pocket and its server share it. The
  uninstaller of Pi Pocket itself offers that. The app's own settings go only when the user says yes. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Settings, Runtime: String;
begin
  if (CurUninstallStep = usUninstall) and AppRunning then
  begin
    SuppressibleMsgBox('Pi Pocket Desktop is running. Uninstall closes it and its local Pi Pocket server now.',
      mbInformation, MB_OK, IDOK);
    StopApp;
  end;

  if CurUninstallStep <> usPostUninstall then
    exit;

  Settings := SettingsDir;
  Runtime := ManagedRuntimeDir;

  if not DirExists(Settings) and not DirExists(Runtime) then
    exit;

  if SuppressibleMsgBox('Also delete the settings of Pi Pocket Desktop?' + #13#10#13#10 + Settings + #13#10 +
    Runtime + #13#10#13#10 + 'Your Pi Pocket data (sessions, sign-ins, server settings) in ' +
    ExpandConstant('{%USERPROFILE}\.pi-pocket') + ' stays in both cases. Choose No to keep the settings.',
    mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
  begin
    DelTree(Settings, True, True, True);
    DelTree(Runtime, True, True, True);
  end;
end;
