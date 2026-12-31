# Installe, lance, met à jour puis désinstalle la vraie version publiée, et vérifie
# qu'il ne reste rien. Prévu pour une machine jetable, avec des droits
# d'administrateur (pour le service NTFS).
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$app = "$env:LOCALAPPDATA\Programs\Volt"
$data = "$env:LOCALAPPDATA\Volt"
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$setup = (Get-Item 'target\dist\volt-*-setup.exe').FullName

function Note([string] $what) {
    # Partage complet : le témoin peut lire au même instant sans faire échouer l'essai.
    $file = [IO.FileStream]::new("$env:PUBLIC\etape.txt", 'Create', 'Write', 'ReadWrite, Delete')
    $bytes = [Text.Encoding]::UTF8.GetBytes("$(Get-Date -Format HH:mm:ss.f) $env:TOUR $what")
    $file.Write($bytes, 0, $bytes.Length); $file.Dispose()
}
function Check([string] $what, [bool] $ok) {
    Note "apres: $what"
    if (-not $ok) { throw "ÉCHEC : $what" }
    # L'heure et la mémoire libre aident à comprendre une machine qui se fige.
    $free = [int]((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB)
    Write-Host "ok : $what [$(Get-Date -Format HH:mm:ss), $free Mo libres]"
}
function Run([string] $file, [string[]] $arguments) {
    Note "pendant: $(Split-Path $file -Leaf) $($arguments[0])"
    $p = Start-Process $file $arguments -PassThru
    if (-not $p.WaitForExit(180000)) { $p.Kill(); throw "ÉCHEC : $file $arguments ne se termine pas" }
    Check "$(Split-Path $file -Leaf) $arguments (code $($p.ExitCode))" ($p.ExitCode -eq 0)
}
function WaitUntil([string] $what, [scriptblock] $test) {
    Note "attente: $what"
    $limit = (Get-Date).AddSeconds(900)
    while (-not (& $test)) {
        if ((Get-Date) -gt $limit) { throw "ÉCHEC : délai dépassé, $what" }
        Start-Sleep -Milliseconds 200
    }
    Write-Host "ok : $what"
}

foreach ($line in Get-Content 'target\dist\SHA256SUMS.txt') {
    $hash, $name = $line -split '  ', 2
    Check "empreinte de $name" ((Get-FileHash "target\dist\$name" -Algorithm SHA256).Hash -eq $hash)
}

# Installation par utilisateur.
Run $setup '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
foreach ($file in 'volt.exe', 'volt-extract.exe', 'volt-service.exe', 'LICENSE.txt', 'THIRD-PARTY-LICENSES.html') {
    Check "$file installé" (Test-Path "$app\$file")
}
Check 'pas en mode portable' (-not (Test-Path "$app\portable.txt"))
Check 'raccourci du menu Démarrer' (Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Volt.lnk")
$info = (Get-Item "$app\volt.exe").VersionInfo
Check "version de volt.exe : $($info.ProductVersion)" ("volt-$($info.ProductVersion)-setup.exe" -eq (Split-Path $setup -Leaf))

# Aucune DLL n'est attendue à côté du programme.
foreach ($file in 'volt.exe', 'volt-extract.exe', 'volt-service.exe') {
    $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes("$app\$file"))
    Check "$file sans VCRUNTIME140.dll" ($text -notmatch 'VCRUNTIME140')
}

# Premier lancement, puis mise à jour pendant que Volt tourne.
Note 'pendant: premier lancement de Volt'
Start-Process "$app\volt.exe" '--background'
WaitUntil 'index des noms enregistré' { Test-Path "$data\names.idx" }
$owners = (Get-Acl $data).Access | ForEach-Object { $_.IdentityReference.Value }
Check "données privées : $owners" (@($owners | Where-Object { $_ -match 'Users|Everyone|Utilisateurs|Tout le monde' }).Count -eq 0)
if (-not $env:SANS_SERVICE) { Run "$app\volt-service.exe" 'install' }
Run $setup '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
Check 'la mise à jour a fermé Volt' (-not (Get-Process volt -ErrorAction Ignore))
Check 'service en marche après la mise à jour' ($env:SANS_SERVICE -or (Get-Service VoltNames).Status -eq 'Running')

# Désinstallation, Volt étant ouvert et lancé au démarrage.
Set-ItemProperty $run Volt "`"$app\volt.exe`" --background"
Note 'pendant: second lancement de Volt'
Start-Process "$app\volt.exe" '--background'
WaitUntil 'Volt relancé' { Get-Process volt -ErrorAction Ignore }
Start-Sleep 3
Run "$app\unins000.exe" '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
WaitUntil 'programme supprimé' { -not (Test-Path $app) }
Check 'données supprimées' (-not (Test-Path $data))
Check 'Volt fermé' (-not (Get-Process volt -ErrorAction Ignore))
Check 'service retiré' (-not (Get-Service VoltNames -ErrorAction Ignore))
Check 'fichiers du service supprimés' (-not (Test-Path "$env:ProgramFiles\Volt Service"))
Check 'démarrage automatique retiré' ($null -eq (Get-ItemProperty $run -Name Volt -ErrorAction Ignore))
Check 'bac à sable retiré' (-not (Test-Path "$env:LOCALAPPDATA\Packages\volt.extract"))
Check 'raccourci supprimé' (-not (Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Volt.lnk"))

# Version portable : rien hors de son dossier.
$portable = Join-Path $env:PUBLIC 'volt-portable'
Expand-Archive (Get-Item 'target\dist\volt-*-portable.zip') $portable
Start-Process "$portable\volt.exe" '--background'
WaitUntil 'index portable enregistré' { Test-Path "$portable\data\names.idx" }
Check 'aucune donnée dans le profil' (-not (Test-Path $data))
Run "$portable\volt.exe" '--uninstall'
Remove-Item $portable -Recurse -Force
Write-Host 'Installation, mise à jour, désinstallation et version portable : ok'
