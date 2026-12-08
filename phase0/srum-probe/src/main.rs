// Phase 0, test (b) part 2: can Rust read per-app network bytes from a SRUDB.dat copy?
// Usage: cargo run --release -- D:\netguard\phase0\results\SRUDB.dat [days]
use std::collections::HashMap;
use std::path::PathBuf;

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_048_576.0
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().expect("pass the path to a SRUDB.dat copy"));
    let days: i64 = args.next().map(|d| d.parse()).transpose()?.unwrap_or(30);

    let started = std::time::Instant::now();
    let records = srum_parser::parse_network_usage(&path)?;
    let names: HashMap<i32, String> = srum_parser::parse_id_map(&path)?
        .into_iter()
        .map(|e| (e.id, e.name))
        .collect();
    let parse_ms = started.elapsed().as_millis();

    let cutoff = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(24 * days);
    let (mut oldest, mut newest) = (None::<jiff::Timestamp>, None::<jiff::Timestamp>);
    let mut per_app: HashMap<i32, (u64, u64)> = HashMap::new();
    for r in &records {
        oldest = Some(oldest.map_or(r.timestamp, |o| o.min(r.timestamp)));
        newest = Some(newest.map_or(r.timestamp, |n| n.max(r.timestamp)));
        if r.timestamp >= cutoff {
            let e = per_app.entry(r.app_id).or_default();
            e.0 += r.bytes_recv;
            e.1 += r.bytes_sent;
        }
    }

    println!("records: {}  id-map entries: {}  parsed in {} ms", records.len(), names.len(), parse_ms);
    println!("history covers: {:?} .. {:?}", oldest, newest);

    let mut rows: Vec<_> = per_app.into_iter().collect();
    rows.sort_by_key(|(_, (down, up))| std::cmp::Reverse(down + up));
    let total: u64 = rows.iter().map(|(_, (d, u))| d + u).sum();
    println!("\nlast {days} days, total {:.1} MB, top 15 apps:", mb(total));
    println!("{:>10} {:>10}  app", "down MB", "up MB");
    for (id, (down, up)) in rows.iter().take(15) {
        let name = names.get(id).map(String::as_str).unwrap_or("<unknown id>");
        println!("{:>10.1} {:>10.1}  {}", mb(*down), mb(*up), name);
    }
    Ok(())
}
