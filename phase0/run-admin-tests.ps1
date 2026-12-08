# Phase 0, tests (b) and (c). Run in an ADMIN PowerShell:
#   powershell -ExecutionPolicy Bypass -File .\run-admin-tests.ps1
# Writes everything to results\admin-tests.txt. Changes nothing permanent:
# the SRUM file is a copy, and the test block lives only as long as a helper process.

$ErrorActionPreference = "Stop"
$here = $PSScriptRoot
$out = Join-Path $here "results"
New-Item -ItemType Directory -Force $out | Out-Null
$log = Join-Path $out "admin-tests.txt"
Set-Content $log "Phase 0 admin tests, $(Get-Date -Format s)"
function Note($msg) { Write-Host $msg; Add-Content $log $msg }

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) { Write-Host "Run this from an admin PowerShell."; exit 1 }

# ---- (b) Copy the locked SRUM usage database with Windows' own tool ----
Note "`n== (b) SRUM copy =="
$dest = Join-Path $out "SRUDB.dat"   # personal usage history: keep it local, never commit it
Remove-Item $dest -ErrorAction SilentlyContinue
& esentutl.exe /y "C:\Windows\System32\sru\SRUDB.dat" /vss /d $dest | Out-Null
if (Test-Path $dest) { Note ("PASS copied SRUDB.dat, {0:N1} MB" -f ((Get-Item $dest).Length / 1MB)) }
else { Note "FAIL esentutl did not produce a copy (exit $LASTEXITCODE)" }

# ---- (c) Dynamic WFP block must vanish when its process is force-killed ----
Note "`n== (c) WFP dynamic block =="
$curl = "C:\Windows\System32\curl.exe"
$url = "http://www.msftconnecttest.com/connecttest.txt"
function CanConnect { & $curl -s -m 8 -o NUL -w "%{http_code}" $url 2>$null }

$before = CanConnect
Note "before block: HTTP $before (expect 200)"

$ready = Join-Path $out "wfp-ready.txt"
Remove-Item $ready -ErrorAction SilentlyContinue
$helper = Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList @(
    "-ExecutionPolicy", "Bypass", "-File", (Join-Path $here "wfp-block.ps1"), "-Program", $curl, "-ReadyFile", $ready)

for ($i = 0; $i -lt 40 -and -not (Test-Path $ready); $i++) { Start-Sleep -Milliseconds 500 }
$state = if (Test-Path $ready) { Get-Content $ready } else { "TIMEOUT" }
Note "helper says: $state"

if ($state -eq "READY") {
    $during = CanConnect
    Note "during block: HTTP '$during' (expect 000 = blocked)"
    Stop-Process -Id $helper.Id -Force          # simulate a crash, no cleanup code runs
    Start-Sleep -Seconds 2
    $after = CanConnect
    Note "after force-kill: HTTP $after (expect 200)"
    $left = (netsh wfp show filters file=- | Select-String "netguard-phase0-spike" | Measure-Object).Count
    Note "leftover filters named netguard-phase0-spike: $left (expect 0)"
    $pass = ($before -eq "200") -and ($during -ne "200") -and ($after -eq "200") -and ($left -eq 0)
    Note ($(if ($pass) { "PASS" } else { "FAIL" }) + " dynamic block test")
} else {
    Stop-Process -Id $helper.Id -Force -ErrorAction SilentlyContinue
    Note "FAIL helper could not add the block"
}
Note "`nDone. Send results\admin-tests.txt back (not SRUDB.dat)."
