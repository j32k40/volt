# Compile Volt et crée, dans target\dist : l'installateur, la version portable et
# leurs empreintes SHA-256.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Join-Path $PSScriptRoot '..')

$version = (cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json).packages.Where({ $_.name -eq 'volt' }).version
cargo build --release --locked -p volt -p volt-extract -p volt-service

$dist = 'target\dist'
$files = 'target\package'
Remove-Item $dist, $files -Recurse -Force -ErrorAction Ignore
New-Item $dist, $files -ItemType Directory | Out-Null
foreach ($name in 'volt', 'volt-extract', 'volt-service') {
    Copy-Item "target\release\$name.exe" $files
}
Copy-Item LICENSE "$files\LICENSE.txt"
cargo about generate --locked -c packaging/about.toml packaging/licenses.hbs -o "$files\THIRD-PARTY-LICENSES.html"

$source = (Resolve-Path $files).Path
$output = (Resolve-Path $dist).Path
& "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" /Qp "/DVersion=$version" "/DSource=$source" "/O$output" packaging\volt.iss

# Ce fichier fait garder à Volt toutes ses données dans son propre dossier.
Set-Content "$files\portable.txt" 'Volt garde ses donnees dans le dossier data, a cote de ce fichier. / Volt keeps its data in the data folder next to this file.'
Compress-Archive "$files\*" "$dist\volt-$version-portable.zip"

# Fins de ligne Unix, pour être lisible aussi par `sha256sum --check`.
$sums = Get-ChildItem $dist -File | ForEach-Object {
    "$((Get-FileHash $_ -Algorithm SHA256).Hash.ToLower())  $($_.Name)`n"
}
Set-Content "$dist\SHA256SUMS.txt" ($sums -join '') -NoNewline
Get-Content "$dist\SHA256SUMS.txt"
