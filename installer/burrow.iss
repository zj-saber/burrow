; Burrow's setup (Inno Setup 6). Build it with installer\build_setup.ps1, which passes:
;   /DAppVersion=1.0.4  /DSourceExe=<path of the Burrow.exe to ship>
;
; A per-user install, no admin rights: %LOCALAPPDATA%\Programs\Burrow, the folder install.ps1 and
; the Python app's updater always used, so this setup installs over either of them. Per user on
; purpose: the in-app updater swaps Burrow.exe in place, which it can't do under Program Files.
; Start menu shortcut, an optional desktop shortcut, and an uninstaller in Settings > Apps.
; Settings (%APPDATA%\Burrow) are never touched, by the setup or the uninstaller.

#ifndef AppVersion
  #error Pass /DAppVersion=x.y.z (installer\build_setup.ps1 does)
#endif
#ifndef SourceExe
  #error Pass /DSourceExe=<path to Burrow.exe> (installer\build_setup.ps1 does)
#endif

[Setup]
; Settings > Apps' entry is ...\Uninstall\Burrow_is1 (handoff.rs keeps its version current
; after in-app updates)
AppId=Burrow
AppName=Burrow
AppVersion={#AppVersion}
AppVerName=Burrow {#AppVersion}
AppPublisher=Burrow
AppPublisherURL=https://github.com/zj-saber/burrow
AppSupportURL=https://github.com/zj-saber/burrow/issues
AppUpdatesURL=https://github.com/zj-saber/burrow/releases
VersionInfoVersion={#AppVersion}
DefaultDirName={userpf}\Burrow
DisableDirPage=auto
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\assets\burrow.ico
UninstallDisplayIcon={app}\Burrow.exe
UninstallDisplayName=Burrow
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; a running Burrow (also one hidden in the tray) is closed so its exe can be replaced
CloseApplications=force
RestartApplications=no
OutputBaseFilename=Burrow-{#AppVersion}-setup

[Tasks]
Name: desktopicon; Description: "Add a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "Burrow.exe"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Burrow"; Filename: "{app}\Burrow.exe"; WorkingDir: "{app}"; Comment: "Burrow file manager"
Name: "{userdesktop}\Burrow"; Filename: "{app}\Burrow.exe"; WorkingDir: "{app}"; Comment: "Burrow file manager"; Tasks: desktopicon

[Run]
Filename: "{app}\Burrow.exe"; Description: "Open Burrow"; Flags: nowait postinstall skipifsilent

[InstallDelete]
; install.ps1's uninstaller: the setup's own uninstaller replaces it
Type: files; Name: "{app}\uninstall.ps1"

[UninstallDelete]
; what in-app updates leave next to the exe
Type: files; Name: "{app}\Burrow.exe.old"
Type: filesandordirs; Name: "{app}\_internal"
Type: dirifempty; Name: "{app}"

[Code]
const
  OldAppsKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Burrow';

function SameFolder(A, B: String): Boolean;
begin
  Result := CompareText(RemoveBackslashUnlessRoot(A), RemoveBackslashUnlessRoot(B)) = 0;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Loc: String;
begin
  // install.ps1 (or the Python app) registered its own Settings > Apps entry for this folder:
  // drop it, so there's one entry, the setup's
  if (CurStep = ssPostInstall) and RegQueryStringValue(HKCU, OldAppsKey, 'InstallLocation', Loc)
     and SameFolder(Loc, ExpandConstant('{app}')) then
    RegDeleteKeyIncludingSubkeys(HKCU, OldAppsKey);
end;

{ Is this command Burrow's from this folder? }
function Ours(Cmd: String): Boolean;
begin
  Result := Pos(Lowercase(ExpandConstant('{app}\Burrow.exe')), Lowercase(Cmd)) > 0;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Cmd, Base: String;
  I: Integer;
begin
  if CurUninstallStep <> usUninstall then
    exit;
  // Tools > Open folders in Burrow: folders and drives open in Explorer again
  for I := 0 to 1 do
  begin
    if I = 0 then Base := 'Software\Classes\Directory\shell' else Base := 'Software\Classes\Drive\shell';
    if RegQueryStringValue(HKCU, Base + '\openinburrow\command', '', Cmd) and Ours(Cmd) then
    begin
      if RegQueryStringValue(HKCU, Base, '', Cmd) and (Cmd = 'openinburrow') then
        RegDeleteValue(HKCU, Base, '');
      RegDeleteKeyIncludingSubkeys(HKCU, Base + '\openinburrow');
    end;
  end;
  // Tools > Win+E opens Burrow
  if RegQueryStringValue(HKCU, 'Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command', '', Cmd) and Ours(Cmd) then
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}');
  // Start with Windows
  if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Burrow', Cmd) and Ours(Cmd) then
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Burrow');
end;
