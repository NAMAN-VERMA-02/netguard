# netguard

A Windows tray app (Rust, planned) for laptops that live on phone hotspots and college Wi-Fi:

- **Hotspot guard:** block background apps that ignore Windows' metered setting (Steam, OneDrive,
  Delivery Optimization), show per-app data use including history from before install, and keep a daily budget.
- **College Wi-Fi re-login:** log back in to captive portals that time out.
- **Drop blame:** log whether a drop was Wi-Fi, router, ISP or DNS.

## Status

Phase 0 (can Windows actually do this?) is in [`phase0/`](phase0). Results so far: [`phase0/RESULTS.md`](phase0/RESULTS.md).
No app yet.

## Design rules

- Never leave the user offline: blocks live in a WFP dynamic session, so Windows drops them if the app dies.
- Never block the app in the foreground.
- One admin prompt, at install. At most one notification per event type per day.
- Per-app numbers must add up to the network total, with "Shared with other devices" and
  "Not attributed to an app" shown as their own lines.
