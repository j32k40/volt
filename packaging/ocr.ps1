# Installe la lecture du texte des images en anglais sur une machine d'essai qui n'en a aucune.
$ErrorActionPreference = 'Stop'
$found = @(Get-WindowsCapability -Online -Name 'Language.OCR*' | Where-Object State -eq 'Installed')
Write-Host "Langues de lecture installées : $(@($found.Name) -join ', ')"
if (-not $found) {
    Add-WindowsCapability -Online -Name 'Language.OCR~~~en-US~0.0.1.0' | Out-Host
}
