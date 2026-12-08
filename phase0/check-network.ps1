# Phase 0, test (a): what does Windows think the current network costs?
# No admin needed. Run once on home Wi-Fi, once on your phone hotspot, once on college Wi-Fi.
# Appends one line per run to results\network.csv.

$null = [Windows.Networking.Connectivity.NetworkInformation, Windows.Networking.Connectivity, ContentType = WindowsRuntime]
$p = [Windows.Networking.Connectivity.NetworkInformation]::GetInternetConnectionProfile()
if (-not $p) { Write-Host "Not connected to any network."; exit 1 }

$cost = $p.GetConnectionCost()
$label = Read-Host "Label for this network (home / hotspot-android / hotspot-iphone / college)"

$row = [pscustomobject]@{
    Time         = (Get-Date).ToString("s")
    Label        = $label
    Profile      = $p.ProfileName
    CostType     = $cost.NetworkCostType        # Unrestricted / Fixed / Variable = metered
    Connectivity = $p.GetNetworkConnectivityLevel()  # ConstrainedInternetAccess = login page (captive portal)
}
$row | Format-List

$out = Join-Path $PSScriptRoot "results"
New-Item -ItemType Directory -Force $out | Out-Null
$row | Export-Csv (Join-Path $out "network.csv") -Append -NoTypeInformation
Write-Host "Saved to results\network.csv"
