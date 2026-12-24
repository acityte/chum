; Makes ChumSetup.exe. Run release.ps1 instead of this file: it fills in the version and the paths.

[Setup]
AppId={{C1F0A0B4-5D0E-4B0E-9A57-3E8E1D6F42C7}
AppName=Chum
AppVersion={#Version}
AppVerName=Chum {#Version}
AppPublisher=acityte
AppPublisherURL=https://github.com/acityte/chum
AppSupportURL=https://github.com/acityte/chum/issues
VersionInfoVersion={#Version}
; Only for this user, so it needs no administrator.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Chum
DisableDirPage=yes
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#Out}
OutputBaseFilename=ChumSetup-{#Version}
SetupIconFile=..\assets\chum.ico
UninstallDisplayIcon={app}\Chum.exe
WizardStyle=modern dynamic
WizardSmallImageFile=icon.png
WizardSmallImageFileDynamicDark=icon.png
; Chum is closed in the code below.
CloseApplications=no

[Tasks]
Name: desktop; Description: "Add an icon to the desktop"; Flags: unchecked

[Files]
Source: "{#Program}"; DestDir: "{app}"; DestName: "Chum.exe"; Flags: ignoreversion
Source: "{#Licenses}\*"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Chum"; Filename: "{app}\Chum.exe"
Name: "{autodesktop}\Chum"; Filename: "{app}\Chum.exe"; Tasks: desktop

[Run]
Filename: "{app}\Chum.exe"; Description: "Open Chum"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; The settings. Nothing else is saved.
Type: files; Name: "{localappdata}\Chum\settings.txt"
Type: dirifempty; Name: "{localappdata}\Chum"

[Code]
const
  WM_CLOSE = $0010;

{ Windows can't replace or delete a program that is open. }
function CloseChum: Boolean;
var
  Window: HWND;
  Tries: Integer;
begin
  Window := FindWindowByClassName('ChumGame');
  if Window <> 0 then
    PostMessage(Window, WM_CLOSE, 0, 0);
  Tries := 0;
  while CheckForMutexes('ChumGameIsRunning') and (Tries < 50) do
  begin
    Sleep(100);
    Tries := Tries + 1;
  end;
  Result := not CheckForMutexes('ChumGameIsRunning');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not CloseChum then
    Result := 'Chum is still open. Close it and try again.';
end;

function InitializeUninstall: Boolean;
begin
  Result := CloseChum;
  if not Result then
    SuppressibleMsgBox('Chum is still open. Close it and try again.', mbError, MB_OK, IDOK);
end;
