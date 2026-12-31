# Essai : envoie l'état de la machine à l'extérieur, pour savoir où et comment elle se fige.
# Le parcours testé n'attend jamais ce témoin.
$url = "https://api.github.com/repos/$env:GITHUB_REPOSITORY/statuses/$env:GITHUB_SHA"
$headers = @{ Authorization = "Bearer $env:GH_TOKEN"; Accept = 'application/vnd.github+json' }
$log = [IO.FileStream]::new("$env:PUBLIC\battement.txt", 'Create', 'Write', 'ReadWrite')
function Keep([string] $text) {
    # Jusqu'au disque : à relire si la machine redémarre.
    $bytes = [Text.Encoding]::UTF8.GetBytes("$text`n")
    $log.Write($bytes, 0, $bytes.Length); $log.Flush($true)
}
$failed = 0; $last = ''; $sent = [DateTime]::MinValue
while ($true) {
    Start-Sleep -Milliseconds 100
    $step = ''
    try {
        # Partage complet : lire ce fichier ne doit jamais gêner le parcours testé.
        $file = [IO.FileStream]::new("$env:PUBLIC\etape.txt", 'Open', 'Read', 'ReadWrite, Delete')
        $step = [IO.StreamReader]::new($file).ReadToEnd().Trim(); $file.Dispose()
    } catch { }
    # Envoyé dès qu'une étape commence, sinon toutes les 5 secondes.
    $new = $step -and $step -ne $last
    if ($new) { $last = $step; Keep $step }
    if (-not ($new -and $step -match 'pendant|attente|tour 2') -and ((Get-Date) - $sent).TotalSeconds -lt 8) { continue }
    $sent = Get-Date
    # Une machine virtuelle imbriquée a-t-elle démarré ?
    $vm = (Get-Process wsl*, vmmem*, vmwp, vmcompute -ErrorAction Ignore | ForEach-Object Name | Sort-Object -Unique) -join ','
    $text = "$(Get-Date -Format HH:mm:ss.f) | $last | vm:$vm"
    $body = @{ state = 'pending'; context = "machine $env:MACHINE"; description = $text.Substring(0, [Math]::Min(138, $text.Length)) } | ConvertTo-Json
    try {
        Invoke-RestMethod $url -Method Post -Headers $headers -Body ([Text.Encoding]::UTF8.GetBytes($body)) -TimeoutSec 5 | Out-Null
        if ($failed) { Keep "RESEAU REVENU $(Get-Date -Format HH:mm:ss) après $failed échecs" }
        $failed = 0
    } catch {
        # Un refus de GitHub n'est pas une panne de réseau.
        if ($_.Exception.Response) { Keep "REFUS $([int]$_.Exception.Response.StatusCode)"; continue }
        $failed++
        Keep "ECHEC RESEAU $failed $(Get-Date -Format HH:mm:ss) $($_.Exception.Message)"
        # Réseau perdu mais machine vivante : elle redémarre pour pouvoir le dire.
        if ($failed -eq 15) {
            Keep "ADAPTATEURS $((Get-NetAdapter | ForEach-Object { "$($_.Name)=$($_.Status)" }) -join ' ')"
            Keep "TROP LONG : redemarrage volontaire"
            Restart-Computer -Force
        }
    }
}
