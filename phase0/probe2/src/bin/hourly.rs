// Phase 0 college-gap check: hour-by-hour on one IST day for one network profile.
// Usage: cargo run --release --bin hourly -- <SRUDB.dat> <L2ProfileId> <day_start_unix>
// For each hour: named-app bytes, id-1 total, the unattributed gap, the top named apps,
// and which programs were busy (CPU) that hour, to guess who owns the unattributed bytes.
use srum::{Entry, Kind};
use std::collections::{BTreeMap, HashMap};

const TICKS_PER_SEC: i64 = 10_000_000;

fn num(e: &Entry, col: &str) -> u64 {
    use ese::Value::*;
    match e.value(col) {
        Some(U8(v)) => *v as u64,
        Some(U16(v)) => *v as u64,
        Some(U32(v)) => *v as u64,
        Some(I16(v)) => (*v).max(0) as u64,
        Some(I32(v)) => (*v).max(0) as u64,
        Some(I64(v)) => (*v).max(0) as u64,
        _ => 0,
    }
}

fn mb(b: u64) -> f64 {
    b as f64 / 1_048_576.0
}

fn short(app: &Option<String>) -> String {
    let a = app.clone().unwrap_or_else(|| "<unnamed>".into());
    a.rsplit('\\').next().unwrap_or(&a).to_string()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [path, profile, day_start] = &a[..] else {
        return Err("usage: hourly <SRUDB.dat> <L2ProfileId> <day_start_unix>".into());
    };
    let (profile, day_start): (u64, i64) = (profile.parse()?, day_start.parse()?);
    let db = srum::read(&std::fs::read(path)?)?;
    let hour_of = |e: &Entry| -> Option<i64> {
        let secs = e.time.and_then(|t| t.ticks())? / TICKS_PER_SEC;
        let h = (secs - day_start).div_euclid(3600);
        (0..24).contains(&h).then_some(h)
    };

    // hour -> (named, total, app -> bytes)
    let mut hours: BTreeMap<i64, (u64, u64, HashMap<String, u64>)> = BTreeMap::new();
    for e in db.entries.iter().filter(|e| e.kind == Some(Kind::NetworkUsage)) {
        if num(e, "L2ProfileId") != profile {
            continue;
        }
        let Some(h) = hour_of(e) else { continue };
        let bytes = num(e, "BytesRecvd") + num(e, "BytesSent");
        let slot = hours.entry(h).or_default();
        if e.app_id == Some(1) {
            slot.1 += bytes;
        } else {
            slot.0 += bytes;
            *slot.2.entry(short(&e.app)).or_default() += bytes;
        }
    }

    // hour -> program -> CPU cycles (foreground + background), from the app usage table
    let mut cpu: BTreeMap<i64, HashMap<String, u64>> = BTreeMap::new();
    for e in db.entries.iter().filter(|e| e.kind == Some(Kind::ApplicationUsage)) {
        let Some(h) = hour_of(e) else { continue };
        let cycles = num(e, "ForegroundCycleTime") + num(e, "BackgroundCycleTime");
        *cpu.entry(h).or_default().entry(short(&e.app)).or_default() += cycles;
    }

    for (h, (named, total, apps)) in &hours {
        let gap = total.saturating_sub(*named);
        println!("hour +{h:02}: named {:.1} MB, total {:.1} MB, unattributed {:.1} MB", mb(*named), mb(*total), mb(gap));
        let mut top: Vec<_> = apps.iter().collect();
        top.sort_by_key(|(_, b)| std::cmp::Reverse(**b));
        for (app, b) in top.iter().take(3) {
            println!("    net  {:>8.1} MB  {app}", mb(**b));
        }
        if gap > 50 * 1_048_576 {
            let mut busy: Vec<_> = cpu.get(h).map(|m| m.iter().collect()).unwrap_or_default();
            busy.sort_by_key(|(_, c)| std::cmp::Reverse(**c));
            for (app, _) in busy.iter().take(8) {
                println!("    cpu  {app}");
            }
        }
    }
    Ok(())
}
