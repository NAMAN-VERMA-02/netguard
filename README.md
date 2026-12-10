# netguard

A small Windows tray app (Rust) for laptops that live on phone hotspots and daily data packs.

Windows already marks most phone hotspots as metered, but that only slows down Windows' own updates.
Steam, Epic, OneDrive, Dropbox and others ignore it and can eat a 1.5 GB daily pack in minutes.
netguard does three things:

- **Blocks listed background apps on metered networks**, and lets them back the moment you're on normal Wi-Fi.
  It never blocks the app you're looking at (or its helpers), so opening Steam yourself still works.
- **Daily data budget** per metered network, counted from the Wi-Fi adapter's own byte counter.
  One notification at 70% and one at 100%, at most once a day each.
- **"Show data use"**: per-network, per-app data use for the last 30 days, read from Windows' own usage log
  (SRUM), so it includes history from before you installed netguard.

## Status: untested outside the author's laptop

The 14 unit tests pass, and the design rests on the checks in [`phase0/RESULTS.md`](phase0/RESULTS.md).
The parts that need admin (the live blocker inside the tray app, install, the usage page) **have not been run
end to end yet**. If you try it, please report back on the test issue.

## Install

Needs Windows 10/11 and admin rights once.

1. Download `netguard.exe` from the [test build](../../releases) or build it: `cd app && cargo build --release`
   (Rust plus the Visual Studio C++ build tools).
2. In an **admin** PowerShell, in the folder with `netguard.exe`:
   ```powershell
   .\netguard.exe selftest
   .\netguard.exe install
   ```
   `selftest` blocks Windows' own `curl.exe` for a second and releases it. `install` copies netguard to
   `C:\Program Files\netguard` and adds a logon task with highest privileges. That's the only admin prompt;
   after that it starts silently at every logon, also on battery.
3. A coloured dot appears in the tray: green = normal network, amber = metered (guarding),
   red = over today's budget, grey = paused.

Settings are in `C:\ProgramData\netguard\config.toml` (tray menu: *Open settings*, then *Reload settings*):

```toml
block_on_metered = ["steam.exe", "steamwebhelper.exe", "OneDrive.exe", "Dropbox.exe", "..."]  # file names
daily_budget_mb = 1500     # 0 = no budget
budget_reset_hour = 0      # local hour the budget starts over
always_metered = []        # network names to treat as metered even if Windows doesn't
never_metered = []         # network names never treated as metered
```

Remove everything (task, program folder, settings, usage data):

```powershell
& "$env:ProgramFiles\netguard\netguard.exe" uninstall
```

## Test it end to end

[`app/e2e-test.ps1`](app/e2e-test.ps1) fakes a hotspot at home: it makes your current Wi-Fi count as metered and
adds `curl.exe` to the block list. It then checks the block, that killing netguard releases it, the budget
counter, going back to normal, and the usage page. It restores your settings and leaves netguard installed.

```powershell
powershell -ExecutionPolicy Bypass -File .\e2e-test.ps1   # admin; netguard.exe next to it
```

It writes `e2e-results.txt`. It contains your Wi-Fi name; remove that before posting it.

## How it works

![netguard pipeline drawn as a circuit board: Every 2 s → Metered? → Block list → WFP filters → Budget → Usage page](docs/pipeline.svg)


- Every 2 s: ask Windows which network carries internet traffic and whether it's metered
  (`ConnectionProfile.GetConnectionCost`), list running programs from the block list, check the foreground
  window, and make the set of blocked programs match.
- Blocks are WFP filters (Windows Filtering Platform) in a **dynamic session**. Windows deletes them itself
  when netguard exits or crashes, so netguard can't leave you offline. Phase 0 proved this with a force-kill.
- The budget counts `InOctets + OutOctets` of the active adapter while on a metered network, and handles
  counter restarts and network switches.
- The usage page copies `SRUDB.dat` with Windows' `esentutl /vss` and parses it with
  [`sootmark-srum`](https://crates.io/crates/sootmark-srum). The copy is deleted right after (it holds about 60 days
  of activity). It skips SRUM's unnamed per-network total row; counting it doubles every figure. It shows
  "Shared with other devices" and "Not attributed to an app" as their own lines, so each network adds up to its
  total. On the author's college Wi-Fi those two lines were 17% of the traffic.

## Known limits

- A connection an app opened before the block keeps running until it closes. New ones are blocked within 2 s.
- Windows' peer-to-peer update sharing (Delivery Optimization) isn't blocked: it runs inside a shared Windows
  process, and blocking that process would block other Windows services too.
- Notifications show "Windows PowerShell" as the sender, because there's no installer that registers an app id.
- The usage page takes about 9 s, most of it Windows' own per-network counter.
- Unsigned exe, so Windows SmartScreen will warn on first run.
