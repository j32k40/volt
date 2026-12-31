# Mémoire et processeur au repos du vrai Volt, avec au moins un million de noms.
# Prévu pour une machine jetable : crée beaucoup de fichiers vides.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Join-Path $PSScriptRoot '..')
$bench = 'target\release\volt-bench.exe'
$dir = Join-Path $env:PUBLIC 'volt-mesure'

Expand-Archive (Get-Item 'target\dist\volt-*-portable.zip') $dir
& $bench files "$dir\fichiers" 1000000
$start = Get-Date
$volt = Start-Process "$dir\volt.exe" '--background' -PassThru
# Écrit à la fin de l'indexation, donc absent jusque-là.
while (-not (Test-Path "$dir\data\names.idx")) {
    if ((Get-Date) - $start -gt [TimeSpan]::FromMinutes(15)) { throw 'indexation trop longue' }
    Start-Sleep -Milliseconds 200
}
$indexed = ((Get-Date) - $start).TotalSeconds
$names = & $bench count "$dir\data\names.idx"
Write-Host ("MESURE indexation sans service : {0} noms en {1:n1} s" -f $names, $indexed)

Start-Sleep 30
$volt.Refresh()
$cpu = $volt.TotalProcessorTime
Start-Sleep 60
$volt.Refresh()
$used = ($volt.TotalProcessorTime - $cpu).TotalMilliseconds
Write-Host ("MESURE au repos avec {0} noms : {1:n1} Mo privés, {2:n1} Mo résidents, {3:n0} ms de processeur en 60 s" -f `
        $names, ($volt.PrivateMemorySize64 / 1e6), ($volt.WorkingSet64 / 1e6), $used)

$start = Get-Date
& "$dir\volt.exe" --quit | Out-Null
Write-Host ("MESURE fermeture : {0:n0} ms" -f ((Get-Date) - $start).TotalMilliseconds)
Remove-Item $dir -Recurse -Force
