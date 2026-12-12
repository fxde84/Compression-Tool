[Setup]
AppId=de.fxde84.compressiontool
AppName=FX Compress & Convert
AppVersion={#AppVersion}
AppPublisher=fxde84
AppPublisherURL=https://github.com/fxde84/FX-Compress-and-Convert
VersionInfoVersion={#FileVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoProductName=FX Compress & Convert
VersionInfoDescription=FX Compress & Convert – Windows-Setup
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={localappdata}\Programs\FX Compress & Convert
DefaultGroupName=FX Compress & Convert
DisableProgramGroupPage=yes
SetupIconFile=src-tauri\icons\icon.ico
UninstallDisplayName=FX Compress & Convert
UninstallDisplayIcon={app}\compression-desktop.exe
WizardStyle=modern
Compression=lzma2
SolidCompression=yes

[Languages]
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
german.PortableFolder=Dieser Ordner enthält die portable Version. Bitte wähle für die Installation einen eigenen Ordner.
english.PortableFolder=This folder contains the portable edition. Choose a separate folder for the installation.
german.OccupiedFolder=Das Setup würde vorhandene Dateien im Zielordner überschreiben. Bitte wähle einen eigenen Installationsordner.
english.OccupiedFolder=Setup would overwrite existing files in this folder. Choose a separate installation folder.

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\FX Compress & Convert"; Filename: "{app}\compression-desktop.exe"; WorkingDir: "{app}"

[Run]
Filename: "{app}\compression-desktop.exe"; Description: "{cm:LaunchProgram,FX Compress && Convert}"; Flags: nowait postinstall skipifsilent

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Target: String;
begin
  Target := AddBackslash(ExpandConstant('{app}'));
  if FileExists(Target + 'portable.flag') then
    Result := CustomMessage('PortableFolder')
  else if not FileExists(Target + 'installed.flag') and
          (FileExists(Target + 'compression-desktop.exe') or FileExists(Target + 'LICENSE') or
           DirExists(Target + 'tools\ffmpeg') or DirExists(Target + 'licenses')) then
    Result := CustomMessage('OccupiedFolder');
end;
