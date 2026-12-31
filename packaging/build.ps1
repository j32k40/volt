# Compile Volt et crée, dans target\dist : l'installateur, la version portable et
# leurs empreintes SHA-256.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Join-Path $PSScriptRoot '..')

$version = (cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json).packages.Where({ $_.name -eq 'volt' }).version
cargo build --release --locked -p volt -p volt-extract -p volt-sense -p volt-service

$dist = 'target\dist'
$files = 'target\package'
$sense = 'target\package-sense'
Remove-Item $dist, $files, $sense -Recurse -Force -ErrorAction Ignore
New-Item $dist, $files, "$sense\sense" -ItemType Directory | Out-Null
foreach ($name in 'volt', 'volt-extract', 'volt-service') {
    Copy-Item "target\release\$name.exe" $files
}
Copy-Item LICENSE "$files\LICENSE.txt"
cargo about generate --locked -c packaging/about.toml packaging/licenses.hbs -o "$files\THIRD-PARTY-LICENSES.html"

# Module de la recherche par le sens, publié à part à cause de son poids.
$module = "$sense\sense"
$model = 'https://huggingface.co/ibm-granite/granite-embedding-97m-multilingual-r2/resolve/d0638e6c9b1f30388df3fd3187951b547c422883'
function Get-Checked([string] $url, [string] $path, [string] $hash) {
    if (-not (Test-Path $path)) { Invoke-WebRequest $url -OutFile $path }
    if ((Get-FileHash $path -Algorithm SHA256).Hash -ne $hash) { throw "Empreinte inattendue : $path" }
}
New-Item 'target\model' -ItemType Directory -Force | Out-Null
Get-Checked "$model/onnx/model_quint8_avx2.onnx" 'target\model\origin.onnx' 'a6022dd8220ea6f6595562a1328ee216f4a94faa55362f2f4747c80f1e78772e'
Get-Checked "$model/tokenizer.json" "$module\tokenizer.json" '4f2842d568e2724370aec203652a42ac783c7937f8347a1a2cc7506d71f1582f'
python packaging/modele.py target\model\origin.onnx "$module\model.onnx"
if ((Get-FileHash "$module\model.onnx" -Algorithm SHA256).Hash -ne 'f6a48e4bcd0150ea83b56bd7bbdee25ba8793fc3d5307676916183f45b0b4607') { throw 'Modèle préparé inattendu' }
Copy-Item 'target\release\volt-sense.exe', 'packaging\MODEL.txt', "$files\THIRD-PARTY-LICENSES.html", "$files\LICENSE.txt" $module

$source = (Resolve-Path $files).Path
$output = (Resolve-Path $dist).Path
& "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" /Qp "/DVersion=$version" "/DSource=$source" "/O$output" packaging\volt.iss
& "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" /Qp "/DVersion=$version" "/DSource=$((Resolve-Path $module).Path)" "/O$output" packaging\sense.iss

# Ce fichier fait garder à Volt toutes ses données dans son propre dossier.
Set-Content "$files\portable.txt" 'Volt garde ses donnees dans le dossier data, a cote de ce fichier. / Volt keeps its data in the data folder next to this file.'
Compress-Archive "$files\*" "$dist\volt-$version-portable.zip"
# À décompresser à côté de volt.exe.
Compress-Archive "$sense\*" "$dist\volt-$version-sense-portable.zip"

# Fins de ligne Unix, pour être lisible aussi par `sha256sum --check`.
$sums = Get-ChildItem $dist -File | ForEach-Object {
    "$((Get-FileHash $_ -Algorithm SHA256).Hash.ToLower())  $($_.Name)`n"
}
Set-Content "$dist\SHA256SUMS.txt" ($sums -join '') -NoNewline
Get-Content "$dist\SHA256SUMS.txt"
