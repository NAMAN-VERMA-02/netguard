// Phase 0 college-gap check: per-day bytes for one network profile, in IST days.
// Usage: cargo run --release --bin daily -- <SRUDB.dat> <L2ProfileId> <start_unix> <end_unix>
// Prints per day: named apps (what the app would show), the id-1 total row, and the gap between them.
use srum::{Entry, Kind};
use std::collections::BTreeMap;

const TICKS_PER_SEC: i64 = 10_000_000;
const IST_OFFSET_SECS: i64 = 5 * 3600 + 30 * 60;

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

fn ist_day(unix: i64) -> String {
    // Civil date from days since 1970 (Howard Hinnant's algorithm), shifted to IST.
    let z = (unix + IST_OFFSET_SECS).div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [path, profile, start, end] = &a[..] else {
        return Err("usage: daily <SRUDB.dat> <L2ProfileId> <start_unix> <end_unix>".into());
    };
    let (profile, start, end): (u64, i64, i64) = (profile.parse()?, start.parse()?, end.parse()?);

    let db = srum::read(&std::fs::read(path)?)?;
    // day -> (named apps, id-1 total row)
    let mut days: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for e in db.entries.iter().filter(|e| e.kind == Some(Kind::NetworkUsage)) {
        if num(e, "L2ProfileId") != profile {
            continue;
        }
        let Some(secs) = e.time.and_then(|t| t.ticks()).map(|t| t / TICKS_PER_SEC) else { continue };
        if secs < start || secs >= end {
            continue;
        }
        let bytes = num(e, "BytesRecvd") + num(e, "BytesSent");
        let slot = days.entry(ist_day(secs)).or_default();
        if e.app_id == Some(1) { slot.1 += bytes } else { slot.0 += bytes }
    }

    println!("day(IST),named_mb,id1_total_mb,unattributed_mb");
    let (mut n, mut t) = (0, 0);
    for (day, (named, total)) in &days {
        println!("{day},{:.1},{:.1},{:.1}", mb(*named), mb(*total), mb(total.saturating_sub(*named)));
        n += named;
        t += total;
    }
    println!("SUM,{:.1},{:.1},{:.1}", mb(n), mb(t), mb(t.saturating_sub(n)));
    Ok(())
}
