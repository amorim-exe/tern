; Tern installer (Inno Setup 6).
; Build:  packaging\windows\build-installer.ps1
;   or:   ISCC /DAppVersion=0.1.0 /DBinDir=..\..\target\release packaging\windows\tern.iss

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef BinDir
  #define BinDir "..\..\target\release"
#endif

[Setup]
AppId={{1ACED005-0272-4B03-A038-8117D75F64ED}
AppName=Tern
AppVersion={#AppVersion}
AppVerName=Tern {#AppVersion}
AppPublisher=amorim-exe
AppPublisherURL=https://github.com/amorim-exe/tern
AppSupportURL=https://github.com/amorim-exe/tern/issues
AppUpdatesURL=https://github.com/amorim-exe/tern/releases
DefaultDirName={autopf}\tern
DefaultGroupName=Tern
DisableProgramGroupPage=yes
; Per-user by default (no admin prompt); the user can choose "all users" instead.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\tern.exe
UninstallDisplayName=Tern
WizardStyle=modern
WizardSmallImageFile=..\..\packaging\linux\icons\64x64\tern.png
Compression=lzma2/ultra64
SolidCompression=yes
ChangesEnvironment=yes
ChangesAssociations=yes
CloseApplications=yes
OutputDir=..\..\dist
OutputBaseFilename=tern-{#AppVersion}-windows-x64-setup
VersionInfoVersion={#AppVersion}
VersionInfoDescription=Tern installer

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[CustomMessages]
english.AddToPath=Add Tern to PATH (run "tern" from any shell)
english.ContextMenu=Add "Open Tern here" to the Explorer right-click menu
english.OpenHere=Open Tern here
brazilianportuguese.AddToPath=Adicionar o Tern ao PATH (executar "tern" de qualquer shell)
brazilianportuguese.ContextMenu=Adicionar "Abrir Tern aqui" ao menu de contexto do Explorer
brazilianportuguese.OpenHere=Abrir Tern aqui

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "addtopath"; Description: "{cm:AddToPath}"
Name: "contextmenu"; Description: "{cm:ContextMenu}"

[Files]
Source: "{#BinDir}\tern.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\config.default.toml"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\assets\fonts\DejaVu-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Tern"; Filename: "{app}\tern.exe"; AppUserModelID: "tern"
Name: "{autodesktop}\Tern"; Filename: "{app}\tern.exe"; Tasks: desktopicon

[Registry]
; Right-click a folder, or the empty space inside one -> "Open Tern here".
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\tern"; ValueType: string; ValueName: ""; ValueData: "{cm:OpenHere}"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\tern"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\tern.exe"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\tern\command"; ValueType: string; ValueName: ""; ValueData: """{app}\tern.exe"" --cwd ""%V"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\tern"; ValueType: string; ValueName: ""; ValueData: "{cm:OpenHere}"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Directory\shell\tern"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\tern.exe"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\tern\command"; ValueType: string; ValueName: ""; ValueData: """{app}\tern.exe"" --cwd ""%1"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Drive\shell\tern"; ValueType: string; ValueName: ""; ValueData: "{cm:OpenHere}"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Drive\shell\tern"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\tern.exe"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Drive\shell\tern\command"; ValueType: string; ValueName: ""; ValueData: """{app}\tern.exe"" --cwd ""%1"""; Tasks: contextmenu

[Run]
Filename: "{app}\tern.exe"; Description: "{cm:LaunchProgram,tern}"; Flags: nowait postinstall skipifsilent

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
  // Your config in %APPDATA%\tern is left in place.
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
