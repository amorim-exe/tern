; myterm installer (Inno Setup 6).
; Build:  packaging\windows\build-installer.ps1
;   or:   ISCC /DAppVersion=0.1.0 /DBinDir=..\..\target\release packaging\windows\myterm.iss

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef BinDir
  #define BinDir "..\..\target\release"
#endif

[Setup]
AppId={{1ACED005-0272-4B03-A038-8117D75F64ED}
AppName=myterm
AppVersion={#AppVersion}
AppVerName=myterm {#AppVersion}
AppPublisher=amorim-exe
AppPublisherURL=https://github.com/amorim-exe/myterm
AppSupportURL=https://github.com/amorim-exe/myterm/issues
AppUpdatesURL=https://github.com/amorim-exe/myterm/releases
DefaultDirName={autopf}\myterm
DefaultGroupName=myterm
DisableProgramGroupPage=yes
; Per-user by default (no admin prompt); the user can choose "all users" instead.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\myterm.exe
UninstallDisplayName=myterm
WizardStyle=modern
WizardSmallImageFile=..\..\packaging\linux\icons\64x64\myterm.png
Compression=lzma2/ultra64
SolidCompression=yes
ChangesEnvironment=yes
ChangesAssociations=yes
CloseApplications=yes
OutputDir=..\..\dist
OutputBaseFilename=myterm-{#AppVersion}-windows-x64-setup
VersionInfoVersion={#AppVersion}
VersionInfoDescription=myterm installer

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[CustomMessages]
english.AddToPath=Add myterm to PATH (run "myterm" from any shell)
english.ContextMenu=Add "Open myterm here" to the Explorer right-click menu
english.OpenHere=Open myterm here
brazilianportuguese.AddToPath=Adicionar o myterm ao PATH (executar "myterm" de qualquer shell)
brazilianportuguese.ContextMenu=Adicionar "Abrir myterm aqui" ao menu de contexto do Explorer
brazilianportuguese.OpenHere=Abrir myterm aqui

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "addtopath"; Description: "{cm:AddToPath}"
Name: "contextmenu"; Description: "{cm:ContextMenu}"

[Files]
Source: "{#BinDir}\myterm.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\config.default.toml"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\assets\fonts\DejaVu-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\myterm"; Filename: "{app}\myterm.exe"; AppUserModelID: "myterm"
Name: "{autodesktop}\myterm"; Filename: "{app}\myterm.exe"; Tasks: desktopicon

[Registry]
; Right-click a folder, or the empty space inside one -> "Open myterm here".
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\myterm"; ValueType: string; ValueName: ""; ValueData: "{cm:OpenHere}"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\myterm"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\myterm.exe"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\myterm\command"; ValueType: string; ValueName: ""; ValueData: """{app}\myterm.exe"" --cwd ""%V"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\myterm"; ValueType: string; ValueName: ""; ValueData: "{cm:OpenHere}"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Directory\shell\myterm"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\myterm.exe"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\myterm\command"; ValueType: string; ValueName: ""; ValueData: """{app}\myterm.exe"" --cwd ""%1"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Drive\shell\myterm"; ValueType: string; ValueName: ""; ValueData: "{cm:OpenHere}"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Drive\shell\myterm"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\myterm.exe"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Drive\shell\myterm\command"; ValueType: string; ValueName: ""; ValueData: """{app}\myterm.exe"" --cwd ""%1"""; Tasks: contextmenu

[Run]
Filename: "{app}\myterm.exe"; Description: "{cm:LaunchProgram,myterm}"; Flags: nowait postinstall skipifsilent

[Code]
// PATH handling: per-user installs edit HKCU\Environment, all-users installs the system PATH.
function EnvRoot: Integer;
begin
  if IsAdminInstallMode then Result := HKEY_LOCAL_MACHINE else Result := HKEY_CURRENT_USER;
end;

function EnvKey: String;
begin
  if IsAdminInstallMode then
    Result := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
  else
    Result := 'Environment';
end;

function PathHas(Paths, Dir: String): Boolean;
begin
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Paths) + ';') > 0;
end;

procedure AddToPath(Dir: String);
var
  Paths: String;
begin
  if not RegQueryStringValue(EnvRoot, EnvKey, 'Path', Paths) then Paths := '';
  if PathHas(Paths, Dir) then exit;
  // Keep a trailing ';' if there was one, so uninstall restores PATH byte for byte.
  if Paths = '' then
    Paths := Dir
  else if Copy(Paths, Length(Paths), 1) = ';' then
    Paths := Paths + Dir + ';'
  else
    Paths := Paths + ';' + Dir;
  RegWriteExpandStringValue(EnvRoot, EnvKey, 'Path', Paths);
end;

procedure RemoveFromPath(Dir: String);
var
  Paths: String;
  P: Integer;
begin
  if not RegQueryStringValue(EnvRoot, EnvKey, 'Path', Paths) then exit;
  Paths := ';' + Paths + ';';
  P := Pos(';' + Uppercase(Dir) + ';', Uppercase(Paths));
  if P = 0 then exit;
  Delete(Paths, P, Length(Dir) + 1);
  Paths := Copy(Paths, 2, Length(Paths) - 2);
  RegWriteExpandStringValue(EnvRoot, EnvKey, 'Path', Paths);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddToPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  // Your config in %APPDATA%\myterm is left in place.
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
