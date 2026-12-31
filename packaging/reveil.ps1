# Essai : lancé au démarrage de Windows, dit pourquoi la machine a redémarré.
param([string] $Url, [string] $Token, [string] $Machine)
[Net.ServicePointManager]::SecurityProtocol = 'Tls12'
$headers = @{ Authorization = "Bearer $Token"; Accept = 'application/vnd.github+json' }
function Send([string] $text) {
    $body = @{ state = 'failure'; context = "machine $Machine"; description = $text.Substring(0, [Math]::Min(138, $text.Length)) } | ConvertTo-Json
    foreach ($try in 1..30) {
        try { Invoke-RestMethod $Url -Method Post -Headers $headers -Body ([Text.Encoding]::UTF8.GetBytes($body)) -TimeoutSec 10 | Out-Null; return }
        catch { Start-Sleep 5 }
    }
}
Send "REDEMARRAGE $(Get-Date -Format HH:mm:ss)"
foreach ($line in Get-Content C:\Users\Public\battement.txt -Tail 8) { Send "JOURNAL $line" }
Start-Sleep 20
$events = Get-WinEvent -FilterHashtable @{ LogName = 'System'; Id = 41, 1001, 1074, 6008; StartTime = (Get-Date).AddMinutes(-60) } -ErrorAction SilentlyContinue
foreach ($e in $events | Select-Object -First 6) {
    $data = if ($e.Id -eq 41) { "code $($e.Properties[0].Value) $($e.Properties[1].Value)" } else { $e.Message -replace '\s+', ' ' }
    Send "EVENEMENT $($e.Id) $($e.TimeCreated.ToString('HH:mm:ss')) $data"
}
Send "VIDAGES : $((Get-ChildItem C:\Windows\Minidump, C:\Windows\MEMORY.DMP -ErrorAction SilentlyContinue | ForEach-Object Name) -join ' ')"
