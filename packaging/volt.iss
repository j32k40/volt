; Installateur par utilisateur : aucun droit d'administrateur.
; Compilé par build.ps1, qui fournit Version et Source.

[Setup]
AppId={{6B0F6C0E-2F1D-4B52-9A53-2C6E0B7E51D4}
AppName=Volt
AppVersion={#Version}
AppPublisher=Volt
AppPublisherURL=https://github.com/j32k40/volt
AppSupportURL=https://github.com/j32k40/volt/issues
DefaultDirName={localappdata}\Programs\Volt
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile=..\LICENSE
SetupIconFile=volt.ico
UninstallDisplayIcon={app}\volt.exe
UninstallDisplayName=Volt
VersionInfoVersion={#Version}
OutputBaseFilename=volt-{#Version}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{userprograms}\Volt"; Filename: "{app}\volt.exe"

[Run]
; Mise à jour : le service déjà installé doit correspondre à la nouvelle version.
Filename: "{app}\volt-service.exe"; Parameters: "install"; Verb: "runas"; Flags: shellexec waituntilterminated; Check: ServiceInstalled
Filename: "{app}\volt.exe"; Description: "{cm:LaunchProgram,Volt}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\volt.exe"; Parameters: "--uninstall"; Flags: waituntilterminated; RunOnceId: "Volt"

[UninstallDelete]
; Index, réglages et statistiques d'usage.
Type: filesandordirs; Name: "{localappdata}\Volt"
; Module de la recherche par le sens, installé à part.
Type: filesandordirs; Name: "{app}\sense"

[CustomMessages]
fr.RemoveService=Le service d'indexation NTFS va d'abord être retiré. Windows demandera votre accord.%n%nDésinstaller Volt ?
en.RemoveService=The NTFS indexing service will be removed first. Windows will ask for your approval.%n%nUninstall Volt?

[Code]
function ServiceInstalled: Boolean;
begin
  Result := FileExists(ExpandConstant('{commonpf64}\Volt Service\volt-service.exe'));
end;

{ Ferme Volt avant de remplacer ses fichiers. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  if FileExists(ExpandConstant('{app}\volt.exe')) then
    if not Exec(ExpandConstant('{app}\volt.exe'), '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
      Result := 'Volt est toujours ouvert. / Volt is still running.';
end;

{ Le service est retiré avant tout fichier : si l'utilisateur refuse, rien n'est
  désinstallé, et il ne reste jamais de service sans Volt. }
function InitializeUninstall: Boolean;
var
  Code: Integer;
begin
  Result := True;
  if ServiceInstalled then
    Result := (UninstallSilent or (MsgBox(CustomMessage('RemoveService'), mbConfirmation, MB_YESNO) = IDYES))
      and Exec(ExpandConstant('{app}\volt.exe'), '--uninstall', '', SW_SHOW, ewWaitUntilTerminated, Code)
      and (Code = 0);
end;
