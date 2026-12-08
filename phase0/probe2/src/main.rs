// Phase 0, test (b) part 2: can Rust read per-app network bytes from a SRUDB.dat copy?
// Usage: cargo run --release -- D:\netguard\phase0\results\SRUDB.dat [days]
use sootmark_common::time::Ts;
use srum::{Entry, Kind};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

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

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_048_576.0
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("pass the path to a SRUDB.dat copy");
    let days: i64 = args.next().map(|d| d.parse()).transpose()?.unwrap_or(30);

    let started = std::time::Instant::now();
    let db = srum::read(&std::fs::read(&path)?)?;
    let parse_ms = started.elapsed().as_millis();

    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    let cutoff = Ts::from_unix_seconds(now - days * 86_400).ticks().unwrap();

    let net: Vec<&Entry> = db.entries.iter().filter(|e| e.kind == Some(Kind::NetworkUsage)).collect();
    let timed: Vec<(i64, Ts)> = net.iter().filter_map(|e| e.time.and_then(|t| Some((t.ticks()?, t)))).collect();
    let oldest = timed.iter().min_by_key(|(k, _)| *k).map(|(_, t)| *t);
    let newest = timed.iter().max_by_key(|(k, _)| *k).map(|(_, t)| *t);
    let show = |t: Option<Ts>| t.and_then(|t| t.to_iso8601());

    let mut per_app: HashMap<String, (u64, u64)> = HashMap::new();
    let mut per_network: HashMap<u64, u64> = HashMap::new();
    for e in &net {
        if e.time.and_then(|t| t.ticks()).map_or(true, |t| t < cutoff) {
            continue;
        }
        // Phase 0 finding: app id 1 has no name and its bytes equal the sum of all named
        // apps, so it is a per-interface total. Counting it doubles every figure.
        if e.app_id == Some(1) {
            continue;
        }
        let (down, up) = (num(e, "BytesRecvd"), num(e, "BytesSent"));
        let app = e.app.clone().unwrap_or_else(|| format!("<id {:?}>", e.app_id));
        let slot = per_app.entry(app).or_default();
        slot.0 += down;
        slot.1 += up;
        *per_network.entry(num(e, "L2ProfileId")).or_default() += down + up;
    }

    println!("all entries: {}  network-usage rows: {}  problems: {}  parsed in {} ms",
        db.entries.len(), net.len(), db.problems.len(), parse_ms);
    for p in db.problems.iter().take(5) {
        println!("  problem: {p}");
    }
    println!("network history covers: {:?} .. {:?}", show(oldest), show(newest));

    let mut rows: Vec<_> = per_app.into_iter().collect();
    rows.sort_by_key(|(_, (d, u))| std::cmp::Reverse(d + u));
    let total: u64 = rows.iter().map(|(_, (d, u))| d + u).sum();
    println!("\nlast {days} days, total {:.1} MB, top 15 apps:", mb(total));
    println!("{:>10} {:>10}  app", "down MB", "up MB");
    for (app, (d, u)) in rows.iter().take(15) {
        println!("{:>10.1} {:>10.1}  {}", mb(*d), mb(*u), app);
    }

    let mut nets: Vec<_> = per_network.into_iter().collect();
    nets.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
    println!("\nby network profile id (L2ProfileId):");
    for (id, b) in nets {
        println!("{:>10.1} MB  profile {}", mb(b), id);
    }
    Ok(())
}
