# Phase 0 results (2026-11-30, the author's laptop, Windows 11 build 26300)

## (a) Windows' metered flag: PARTLY TESTED
- Read with the WinRT `ConnectionProfile.GetConnectionCost()` API, no admin needed.
- Home Wi-Fi "home-5G": `Unrestricted`, as expected.
- NOT YET RUN: phone hotspot (should say `Fixed` or `Variable`) and college Wi-Fi before login
  (should say `ConstrainedInternetAccess`). Run `check-network.ps1` on both.

## (b) Usage history from SRUM: PASS, with two findings
- Copy: `esentutl /y ... /vss` copied the locked SRUDB.dat (79.4 MB, clean shutdown, 4 KB pages). Needs admin.
- Parser `srum-parser 0.4.0`: FAILED on this file ("page 15: tag array overflows page boundary").
- Parser `sootmark-srum 0.1.0`: PASS. 138,781 rows, 17,293 network rows, 0 problems, 662 ms (release build).
  History covers 2026-10-02 to 2026-11-30 (59 days). It also gives `L2ProfileId` (which network).
- Network names: `L2ProfileId` = `ProfileIndex` under `HKLM\SOFTWARE\Microsoft\WlanSvc\Interfaces\*\Profiles\{GUID}`,
  and the name is in `C:\ProgramData\Microsoft\Wlansvc\Profiles\Interfaces\*\{GUID}.xml`. Readable without admin.
- **Finding 1: app id 1 is an unnamed per-interface TOTAL.** Counting it doubles every figure
  (208,862 MB with it, 102,508 MB without). The probe now skips it.
- **Finding 2: accuracy vs Windows' own per-network counter** (`GetNetworkUsageAsync`, same 30 days):

  | Network | SRUM (named apps) | Windows counter | Difference |
  |---|---|---|---|
  | home-5G | 55,688.9 MB | 55,919.4 MB | -0.4% |
  | home-4G | 27,952.2 MB | 28,031.7 MB | -0.3% |
  | friend-hotspot | 7,210.5 MB | 7,316.7 MB | -1.5% |
  | college | 11,653.4 MB | 14,009.9 MB | **-16.8% (unexplained)** |

  **college gap explained (2026-12-07).** Same fixed window (2026-10-31T14:00Z to 2026-11-30T14:00Z), tools
  `probe2 --bin daily` and `--bin hourly`:
  - SRUM did NOT lose the traffic. The id-1 total row equals Windows' counter exactly on college (14,009.9 MB),
    home-4G (28,031.7) and friend-hotspot (7,316.7). home-5G is 302 MB higher on Windows' side,
    probably the last hour before the copy, not yet flushed to the file. Windows' counter and SRUM's id-1
    row look like the same source.
  - The gap is traffic on the network that no local program owns. Unattributed share: 5G 0.02%, 4G 0.3%,
    friend-hotspot 1.5%, college 16.8% (2,356.5 MB).
  - 1,295.6 MB of it (55%) is **shared traffic**: this laptop's Mobile Hotspot passing college Wi-Fi to other
    devices. Windows' counter with `Shared=Yes` gives 1,295.6 MB; 1,188.0 MB of it on 16 Nov, matching
    that day's gap (one hour, 16:00-17:00 IST, had 726.9 MB unattributed against 75 MB of Chrome).
  - The other 1,060.9 MB (7.6% of college traffic) is still unexplained: not shared, no owning program.
    It's spread over every college day (9-296 MB per day), and much higher than on home networks.
  - **Product rule from this:** per-app views must show two extra lines, "Shared with other devices" and
    "Not attributed to an app", so the per-app list always adds up to the network total. Never hide them.
- Useful product evidence: Delivery Optimization (`DoSvc`, Windows' peer-to-peer update sharing)
  moved 9.1 GB in 30 days on this laptop.

## (c) Block that disappears on crash: PASS
- WFP dynamic session blocked `curl.exe` (HTTP 000), force-kill of the helper restored it (HTTP 200),
  0 leftover filters.

## Still open before Phase 1
1. Run `check-network.ps1` on the phone hotspot and on college Wi-Fi before logging in.
2. college gap: 55% explained (shared hotspot traffic). The remaining 7.6% unattributed on college is open;
   check whether it also appears on other college/office networks before treating it as normal.
3. Check what the college's login page runs on (Sophos, Fortinet, other) for the re-login feature.
