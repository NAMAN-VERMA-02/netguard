# netguard end-to-end test. Run from an ADMIN PowerShell, either in app\ after `cargo build --release`,
# or in a folder holding this script next to a downloaded netguard.exe:
#   powershell -ExecutionPolicy Bypass -File .\e2e-test.ps1
# It installs netguard, makes your CURRENT Wi-Fi count as metered, adds Windows' curl.exe to the block list,
# checks the block, the crash release and the budget, then restores your settings and leaves netguard installed.
# Results: e2e-results.txt next to this script.

$ErrorActionPreference = "Stop"
$log = Join-Path $PSScriptRoot "e2e-results.txt"
Set-Content $log "netguard e2e, $(Get-Date -Format s)"
$fails = 0
function Note($m) { Write-Host $m; Add-Content $log $m }
function Check($name, $ok, $detail) { if ($ok) { Note "PASS $name ($detail)" } else { Note "FAIL $name ($detail)"; $script:fails++ } }
function Code { & "$env:SystemRoot\System32\curl.exe" -s -m 8 -o NUL -w "%{http_code}" http://www.msftconnecttest.com/connecttest.txt 2>$null }
function Restart-Guard { schtasks /End /TN netguard | Out-Null; Start-Sleep 1; schtasks /Run /TN netguard | Out-Null; Start-Sleep 6 }

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) { Write-Host "Run this from an admin PowerShell."; exit 1 }
$exe = @("target\release\netguard.exe", "netguard.exe") | ForEach-Object { Join-Path $PSScriptRoot $_ } | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $exe) { Write-Host "Put netguard.exe next to this script, or build first: cargo build --release"; exit 1 }
Note "Windows $([Environment]::OSVersion.Version), netguard.exe $((Get-FileHash $exe).Hash.Substring(0,12))"

# 1. Blocker selftest (blocks curl, releases it)
$st = & $exe selftest | Out-String
Check "selftest" ($st -match "^PASS") $st.Trim()

# 2. Install: logon task + copy in Program Files, starts the tray copy
& $exe install | Out-Null
Start-Sleep 4
$task = schtasks /Query /TN netguard /XML | Out-String
Check "logon task created" ($task -match "HighestAvailable" -and $task -match "<ExecutionTimeLimit>PT0S") "highest privileges, no 3-day limit"
Check "battery allowed" ($task -match "<DisallowStartIfOnBatteries>false") "starts on battery"
Check "tray copy running" ([bool](Get-Process netguard -ErrorAction SilentlyContinue)) "process found"

# 3. Pretend the current Wi-Fi is a hotspot and block curl.exe
$cfgPath = "$env:ProgramData\netguard\config.toml"
$backup = Get-Content $cfgPath -Raw
$null = [Windows.Networking.Connectivity.NetworkInformation, Windows.Networking.Connectivity, ContentType = WindowsRuntime]
$net = [Windows.Networking.Connectivity.NetworkInformation]::GetInternetConnectionProfile().ProfileName
$test = $backup -replace 'always_metered = \[\]', "always_metered = [`"$net`"]" -replace 'block_on_metered = \[', "block_on_metered = [`n    `"curl.exe`","
Set-Content $cfgPath $test -Encoding utf8
$budgetBefore = if (Test-Path "$env:ProgramData\netguard\budget.json") { Get-Content "$env:ProgramData\netguard\budget.json" -Raw } else { "" }
Restart-Guard

# curl only gets blocked while it is RUNNING, so start a slow download and test a second curl alongside it
$slow = Start-Process "$env:SystemRoot\System32\curl.exe" -ArgumentList "-s -o NUL --limit-rate 2k -m 60 https://speed.cloudflare.com/__down?bytes=10000000" -PassThru -WindowStyle Hidden
Start-Sleep 5
$during = Code
Check "listed app blocked on metered network" ($during -ne "200") "HTTP '$during', expect 000"

# 4. Crash: force-kill the guard, the block must vanish
Stop-Process -Name netguard -Force
Start-Sleep 2
$afterKill = Code
Check "block released when netguard is killed" ($afterKill -eq "200") "HTTP $afterKill"
Stop-Process -Id $slow.Id -Force -ErrorAction SilentlyContinue

# 5. Budget counts bytes on the "metered" network (saved every 60 s, and on quit)
Restart-Guard
Invoke-WebRequest "https://speed.cloudflare.com/__down?bytes=5000000" -UseBasicParsing -OutFile NUL -TimeoutSec 60 | Out-Null
Start-Sleep 65
$budgetAfter = Get-Content "$env:ProgramData\netguard\budget.json" -Raw -ErrorAction SilentlyContinue
Check "budget counted traffic" ($budgetAfter -and $budgetAfter -ne $budgetBefore -and $budgetAfter -match [regex]::Escape($net)) ($budgetAfter -replace '\s+', ' ')

# 6. Restore settings: nothing is metered, curl works
Set-Content $cfgPath $backup -Encoding utf8
Restart-Guard
$restored = Code
Check "back to normal after settings restored" ($restored -eq "200") "HTTP $restored"

# 7. Usage page (copies SRUM, about 10 s)
$t = Measure-Command { $rep = & $exe report | Out-String }
Check "usage page built" (Test-Path "$env:ProgramData\netguard\usage.html") ("{0:N1} s" -f $t.TotalSeconds)
Check "SRUM copy deleted after use" (-not (Test-Path "$env:ProgramData\netguard\srum-copy.dat")) "no srum-copy.dat left"

Note ""
Note $(if ($fails -eq 0) { "ALL PASSED" } else { "$fails FAILED" })
Note "netguard stays installed. Remove it any time with: & '$env:ProgramFiles\netguard\netguard.exe' uninstall"
