# Contre-expérience : la même lecture du disque, au même moment, sans que Volt tourne.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.IO; using System.Threading;
public static class Walker {
    public static long Walk(string root, int threads) {
        var todo = new Stack<string>(); todo.Push(root);
        int open = 1; long names = 0; var gate = new object();
        var options = new EnumerationOptions { IgnoreInaccessible = true, AttributesToSkip = 0 };
        var all = new List<Thread>();
        for (int n = 0; n < threads; n++) {
            var t = new Thread(() => {
                while (true) {
                    string dir;
                    lock (gate) {
                        while (todo.Count == 0) { if (open == 0) return; Monitor.Wait(gate); }
                        dir = todo.Pop();
                    }
                    var below = new List<string>(); long count = 0;
                    try {
                        foreach (var e in new DirectoryInfo(dir).EnumerateFileSystemInfos("*", options)) {
                            count++;
                            if ((e.Attributes & FileAttributes.Directory) != 0 && (e.Attributes & FileAttributes.ReparsePoint) == 0) below.Add(e.FullName);
                        }
                    } catch (Exception) { }
                    lock (gate) {
                        names += count; open += below.Count - 1;
                        foreach (var b in below) todo.Push(b);
                        Monitor.PulseAll(gate);
                    }
                }
            });
            t.Priority = ThreadPriority.Lowest; t.Start(); all.Add(t);
        }
        foreach (var t in all) t.Join();
        return names;
    }
}
'@
function Note([string] $what) { "$(Get-Date -Format HH:mm:ss) $what" | Set-Content "$env:PUBLIC\etape.txt" }
if (Get-Process volt, volt-service -ErrorAction Ignore) { throw 'Volt tourne encore' }
$setup = (Get-Item 'target\dist\volt-*-setup.exe').FullName
Note 'tour 1 pendant: installation, sans lancer Volt'
$p = Start-Process $setup '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru; $p.WaitForExit()
foreach ($n in 1..3) {
    foreach ($drive in 'C:\', 'D:\') {
        if (-not (Test-Path $drive)) { continue }
        Note "tour 1 lecture $n de $drive"
        $watch = [Diagnostics.Stopwatch]::StartNew()
        $names = [Walker]::Walk($drive, 8)
        Write-Host "lecture $n de $drive : $names noms en $([int]$watch.Elapsed.TotalSeconds) s"
    }
}
Note 'tour 2 fin'
Start-Sleep 7
