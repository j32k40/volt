# Essai : envoie l'état de la machine à l'extérieur, pour savoir où elle se fige.
$url = "https://api.github.com/repos/$env:GITHUB_REPOSITORY/statuses/$env:GITHUB_SHA"
$headers = @{ Authorization = "Bearer $env:GH_TOKEN"; Accept = 'application/vnd.github+json' }
$failed = 0
$note = ''
while ($true) {
    $step = Get-Content "$env:PUBLIC\etape.txt" -ErrorAction Ignore
    $free = [int]((Get-CimInstance Win32_OperatingSystem -OperationTimeoutSec 5).FreePhysicalMemory / 1KB)
    $text = "$(Get-Date -Format HH:mm:ss) | $step | $free Mo $note"
    $body = @{ state = 'pending'; context = "machine $env:MACHINE"; description = $text.Substring(0, [Math]::Min(138, $text.Length)) } | ConvertTo-Json
    try {
        Invoke-RestMethod $url -Method Post -Headers $headers -Body ([Text.Encoding]::UTF8.GetBytes($body)) -TimeoutSec 10 | Out-Null
        $failed = 0
    } catch {
        $failed++
        "$text ECHEC ENVOI $failed : $($_.Exception.Message)" | Add-Content "$env:PUBLIC\battement.txt"
        if ($failed -eq 3) {
            $note = "| RESEAU PERDU a $(Get-Date -Format HH:mm:ss)"
            (Get-NetAdapter | Out-String) + (ipconfig /all | Out-String) + (Get-NetFirewallProfile | Out-String) | Add-Content "$env:PUBLIC\battement.txt"
        }
        if ($failed -eq 20) { Get-NetAdapter | Restart-NetAdapter -ErrorAction Ignore }
    }
    Start-Sleep -Milliseconds 1500
}
