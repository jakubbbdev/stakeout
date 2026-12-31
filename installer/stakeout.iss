; Builds stakeout-setup.exe with Inno Setup: iscc /DVersion=1.2.3 installer\stakeout.iss
#ifndef Version
  #error Pass the version with /DVersion=...
#endif

[Setup]
AppId={{7C1E2B0B-6C0A-4E0B-9D5C-3F6B8E1A52D4}
AppName=stakeout
AppVersion={#Version}
AppPublisher=jakubbbdev
AppPublisherURL=https://github.com/jakubbbdev/stakeout
DefaultDirName={localappdata}\Programs\stakeout
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible or arm64
LicenseFile=..\LICENSE
OutputDir=..
OutputBaseFilename=stakeout-setup
UninstallDisplayIcon={app}\stakeout.exe
WizardStyle=modern
SolidCompression=yes
ChangesEnvironment=yes

[Tasks]
Name: "path"; Description: "Add stakeout to PATH"
Name: "menu"; Description: "Add ""Open with stakeout"" to the context menu of folders"

[Files]
Source: "..\target\x86_64-pc-windows-msvc\release\stakeout.exe"; DestDir: "{app}"; Check: not IsArm64; Flags: ignoreversion
Source: "..\target\aarch64-pc-windows-msvc\release\stakeout.exe"; DestDir: "{app}"; Check: IsArm64; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\stakeout demo"; Filename: "{app}\stakeout.exe"; Parameters: "--demo"

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{code:ExtendedPath}"; Tasks: path
; The trailing \. keeps the closing quote intact for drive roots such as C:\
Root: HKCU; Subkey: "Software\Classes\Directory\shell\stakeout"; ValueType: string; ValueData: "Open with stakeout"; Tasks: menu; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\shell\stakeout\command"; ValueType: string; ValueData: """{app}\stakeout.exe"" ""%1\."""; Tasks: menu
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\stakeout"; ValueType: string; ValueData: "Open with stakeout"; Tasks: menu; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\stakeout\command"; ValueType: string; ValueData: """{app}\stakeout.exe"" ""%V\."""; Tasks: menu

[Run]
Filename: "{app}\stakeout.exe"; Parameters: "--demo"; Description: "Show the demo"; Flags: postinstall nowait skipifsilent

[Code]
function UserPath: String;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Result) then
    Result := '';
end;

function ExtendedPath(Param: String): String;
var
  Dir: String;
begin
  Result := UserPath;
  Dir := ExpandConstant('{app}');
  if Pos(';' + Lowercase(Dir) + ';', ';' + Lowercase(Result) + ';') > 0 then
    exit;
  if (Result <> '') and (Result[Length(Result)] <> ';') then
    Result := Result + ';';
  Result := Result + Dir;
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Path, Dir: String;
  Start: Integer;
begin
  if Step <> usPostUninstall then
    exit;
  Path := ';' + UserPath + ';';
  Dir := ExpandConstant('{app}');
  Start := Pos(';' + Lowercase(Dir) + ';', Lowercase(Path));
  if Start = 0 then
    exit;
  Delete(Path, Start, Length(Dir) + 1);
  Path := Copy(Path, 2, Length(Path) - 2);
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Path);
end;
