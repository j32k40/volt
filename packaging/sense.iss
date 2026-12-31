; Module séparé de la recherche par le sens, ajouté dans le dossier de Volt.
; Compilé par build.ps1, qui fournit Version et Source. Retiré avec Volt.

[Setup]
AppId={{0E2C7C1B-5B0B-4C55-8E0C-0B3A5F0F6E21}
AppName=Volt – recherche par le sens
AppVersion={#Version}
AppPublisher=Volt
AppPublisherURL=https://github.com/j32k40/volt
DefaultDirName={localappdata}\Programs\Volt\sense
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile=..\LICENSE
SetupIconFile=volt.ico
Uninstallable=no
VersionInfoVersion={#Version}
OutputBaseFilename=volt-{#Version}-sense-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion

[CustomMessages]
fr.VoltFirst=Installez d'abord Volt.
en.VoltFirst=Install Volt first.

[Code]
{ Volt est fermé pendant le remplacement : il a pu lancer ce module. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
  Volt: String;
begin
  Volt := ExpandConstant('{localappdata}\Programs\Volt\volt.exe');
  Result := '';
  if not FileExists(Volt) then
    Result := CustomMessage('VoltFirst')
  else if not Exec(Volt, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
    Result := 'Volt est toujours ouvert. / Volt is still running.';
end;
