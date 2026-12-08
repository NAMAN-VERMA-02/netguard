//! "Show usage": per-network, per-app data use for the last 30 days, from Windows' own SRUM log.
//! SRUM is written about once an hour, so the newest hour can be missing; the page says so.
use std::collections::BTreeMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TICKS_PER_SEC: i64 = 10_000_000;
/// In SRUM's network table, app id 1 has no name and its rows are the per-network totals.
/// Counting it as an app doubles every figure (phase0/RESULTS.md, finding 1).
const TOTAL_ROW_APP_ID: i64 = 1;

#[derive(Debug, Clone)]
pub struct Row {
    pub profile: u64,
    pub app_id: Option<i64>,
    pub app: Option<String>,
    pub bytes: u64,
    /// 100 ns ticks since 1970 UTC.
    pub ticks: i64,
}

#[derive(Debug, Default, PartialEq)]
pub struct NetUsage {
    /// Named programs, biggest first.
    pub apps: Vec<(String, u64)>,
    pub named_total: u64,
    /// What Windows counted on the network in all.
    pub total: u64,
}

pub fn aggregate(rows: &[Row], since_ticks: i64) -> BTreeMap<u64, NetUsage> {
    let mut nets: BTreeMap<u64, (BTreeMap<String, u64>, u64)> = BTreeMap::new();
    for r in rows.iter().filter(|r| r.ticks >= since_ticks) {
        let (apps, total) = nets.entry(r.profile).or_default();
        if r.app_id == Some(TOTAL_ROW_APP_ID) {
            *total += r.bytes;
        } else {
            let name = r.app.clone().unwrap_or_else(|| format!("app id {}", r.app_id.unwrap_or(-1)));
            *apps.entry(name).or_default() += r.bytes;
        }
    }
    nets.into_iter()
        .map(|(profile, (apps, total))| {
            let mut apps: Vec<_> = apps.into_iter().collect();
            apps.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            let named_total = apps.iter().map(|a| a.1).sum();
            (profile, NetUsage { apps, named_total, total: total.max(named_total) })
        })
        .collect()
}

fn read_rows(srum_copy: &Path) -> Result<Vec<Row>, String> {
    let bytes = std::fs::read(srum_copy).map_err(|e| format!("reading the SRUM copy: {e}"))?;
    let db = srum::read(&bytes).map_err(|e| format!("parsing SRUM: {e}"))?;
    let num = |e: &srum::Entry, col: &str| -> u64 {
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
    };
    Ok(db
        .entries
        .iter()
        .filter(|e| e.kind == Some(srum::Kind::NetworkUsage))
        .filter_map(|e| {
            Some(Row {
                profile: num(e, "L2ProfileId"),
                app_id: e.app_id,
                app: e.app.clone(),
                bytes: num(e, "BytesRecvd") + num(e, "BytesSent"),
                ticks: e.time.and_then(|t| t.ticks())?,
            })
        })
        .collect())
}

/// SRUM's L2ProfileId -> Wi-Fi name, from the registry and the saved profile XML.
fn profile_names() -> BTreeMap<u64, String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let mut out = BTreeMap::new();
    let Ok(ifaces) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\WlanSvc\Interfaces") else {
        return out;
    };
    for iface in ifaces.enum_keys().flatten() {
        let Ok(profiles) = ifaces.open_subkey(format!(r"{iface}\Profiles")) else { continue };
        for guid in profiles.enum_keys().flatten() {
            let Ok(index) = profiles.open_subkey(&guid).and_then(|k| k.get_value::<u32, _>("ProfileIndex")) else {
                continue;
            };
            let xml = PathBuf::from(r"C:\ProgramData\Microsoft\Wlansvc\Profiles\Interfaces").join(&iface).join(format!("{guid}.xml"));
            // shortcut: reads the first <name> by string search; fine for Windows' own profile XML.
            if let Some(name) = std::fs::read_to_string(xml).ok().and_then(|x| {
                let start = x.find("<name>")? + 6;
                Some(x[start..start + x[start..].find("</name>")?].to_string())
            }) {
                out.insert(u64::from(index), name);
            }
        }
    }
    out
}

/// Bytes other devices used through this PC's Mobile Hotspot, per network, from Windows' counter.
/// Each query costs a few seconds, so ask only about the networks the page shows.
fn shared_bytes(networks: &[&str], since_unix: i64, until_unix: i64) -> BTreeMap<String, u64> {
    use windows::Foundation::DateTime;
    use windows::Networking::Connectivity::*;
    let to_dt = |unix: i64| DateTime { universal_time: (unix + 11_644_473_600) * TICKS_PER_SEC };
    let mut out = BTreeMap::new();
    let Ok(profiles) = NetworkInformation::GetConnectionProfiles() else { return out };
    for p in profiles {
        let Ok(name) = p.ProfileName().map(|n| String::from_utf16_lossy(&n)) else { continue };
        if !networks.contains(&name.as_str()) || out.contains_key(&name) {
            continue;
        }
        let states = NetworkUsageStates { Roaming: TriStates::DoNotCare, Shared: TriStates::Yes };
        let bytes = p
            .GetNetworkUsageAsync(to_dt(since_unix), to_dt(until_unix), DataUsageGranularity::Total, states)
            .and_then(|op| op.join())
            .map(|usage| usage.into_iter().map(|u| u.BytesReceived().unwrap_or(0) + u.BytesSent().unwrap_or(0)).sum())
            .unwrap_or(0);
        out.insert(name, bytes);
    }
    out
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn friendly(app: &str) -> (String, String) {
    let short = app.rsplit('\\').next().unwrap_or(app).to_string();
    let note = match short.as_str() {
        "DoSvc" => "Delivery Optimization (Windows sharing updates with other PCs)",
        "wuauserv" => "Windows Update",
        "BITS" => "Background downloads (Windows and other apps)",
        "InstallService" => "Microsoft Store installs",
        _ => "",
    };
    (short, note.to_string())
}

fn mb(b: u64) -> String {
    format!("{:.1}", b as f64 / 1_048_576.0)
}

/// The networks the page lists: biggest first, at most 8, at least 1 MB each.
fn shown_networks(nets: &BTreeMap<u64, NetUsage>) -> Vec<u64> {
    let mut order: Vec<_> = nets.iter().filter(|(_, n)| n.total >= 1_048_576).collect();
    order.sort_by(|a, b| b.1.total.cmp(&a.1.total));
    order.into_iter().take(8).map(|(id, _)| *id).collect()
}

pub fn render(nets: &BTreeMap<u64, NetUsage>, names: &BTreeMap<u64, String>, shared: &BTreeMap<u64, u64>, days: i64) -> String {
    let mut body = String::new();
    for id in shown_networks(nets) {
        let (id, n) = (&id, &nets[&id]);
        let name = names.get(id).cloned().unwrap_or_else(|| if *id == 0 { "Other connections".into() } else { format!("Network {id}") });
        let shared = shared.get(id).copied().unwrap_or(0).min(n.total.saturating_sub(n.named_total));
        let unattributed = n.total.saturating_sub(n.named_total).saturating_sub(shared);
        body += &format!("<section><h2>{}</h2><p class=total>{} MB in {days} days</p><table>", esc(&name), mb(n.total));
        for (app, bytes) in n.apps.iter().take(15) {
            let (short, note) = friendly(app);
            let note = if note.is_empty() { String::new() } else { format!(" <span class=note>{}</span>", esc(&note)) };
            body += &format!("<tr><td title=\"{}\">{}{note}</td><td>{} MB</td></tr>", esc(app), esc(&short), mb(*bytes));
        }
        let rest: u64 = n.apps.iter().skip(15).map(|a| a.1).sum();
        if rest > 0 {
            body += &format!("<tr><td>{} other apps</td><td>{} MB</td></tr>", n.apps.len() - 15, mb(rest));
        }
        body += &format!("<tr class=extra><td>Shared with other devices (this PC's hotspot)</td><td>{} MB</td></tr>", mb(shared));
        body += &format!("<tr class=extra><td>Not attributed to an app by Windows</td><td>{} MB</td></tr>", mb(unattributed));
        body += "</table></section>";
    }
    format!(
        "<!DOCTYPE html><html lang=en><meta charset=utf-8><title>netguard: data use</title><style>\
         body{{font:15px/1.45 system-ui,sans-serif;max-width:760px;margin:2rem auto;padding:0 1rem;color:#1d1d1f}}\
         h1{{font-size:1.4rem}} h2{{font-size:1.1rem;margin:2rem 0 .2rem}} .total{{margin:0 0 .5rem;color:#555}}\
         table{{width:100%;border-collapse:collapse}} td{{padding:.3rem .4rem;border-bottom:1px solid #e5e5e5}}\
         td:last-child{{text-align:right;white-space:nowrap;font-variant-numeric:tabular-nums}}\
         .extra td{{color:#555;font-style:italic}} .note{{color:#777;font-size:.85em}}\
         @media (prefers-color-scheme:dark){{body{{background:#161616;color:#eee}} td{{border-color:#333}} .total,.extra td,.note{{color:#aaa}}}}\
         </style><h1>Data use per network, last {days} days</h1>\
         <p>From Windows' own usage log (SRUM). It is saved about once an hour, so the latest hour may be missing.\
         Each network's apps plus the two grey lines add up to that network's total.</p>{body}</html>"
    )
}

/// Copies SRUM, builds the page, deletes the copy (it's ~60 days of the user's activity) and returns the page path.
pub fn build(data_dir: &Path, days: i64) -> Result<PathBuf, String> {
    let copy = data_dir.join("srum-copy.dat");
    let _ = std::fs::remove_file(&copy);
    let out = Command::new("esentutl.exe")
        .args(["/y", r"C:\Windows\System32\sru\SRUDB.dat", "/vss", "/d"])
        .arg(&copy)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("running esentutl: {e}"))?;
    if !copy.exists() {
        return Err(format!("esentutl could not copy SRUM (exit {:?})", out.status.code()));
    }
    let page = build_from_copy(&copy, data_dir, days);
    let _ = std::fs::remove_file(&copy);
    page
}

/// The part of `build` after the copy; also used to check the page against a saved copy.
pub fn build_from_copy(copy: &Path, data_dir: &Path, days: i64) -> Result<PathBuf, String> {
    let rows = read_rows(copy)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs() as i64;
    let since = now - days * 86_400;
    let nets = aggregate(&rows, since * TICKS_PER_SEC);
    let names = profile_names();
    let shown: Vec<&str> = shown_networks(&nets).iter().filter_map(|id| names.get(id).map(String::as_str)).collect();
    let by_name = shared_bytes(&shown, since, now);
    let shared = names.iter().filter_map(|(id, n)| Some((*id, *by_name.get(n)?))).collect();
    let page = data_dir.join("usage.html");
    std::fs::write(&page, render(&nets, &names, &shared, days)).map_err(|e| format!("writing the page: {e}"))?;
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(profile: u64, app_id: i64, app: &str, mb: u64, ticks: i64) -> Row {
        Row { profile, app_id: Some(app_id), app: (!app.is_empty()).then(|| app.to_string()), bytes: mb * 1_048_576, ticks }
    }

    #[test]
    fn total_row_is_not_an_app_and_old_rows_are_skipped() {
        let rows = vec![
            row(7, 1, "", 100, 50),
            row(7, 20, "chrome.exe", 60, 50),
            row(7, 21, "DoSvc", 30, 50),
            row(7, 20, "chrome.exe", 999, 10), // before the window
            row(8, 20, "chrome.exe", 5, 50),   // no total row: total falls back to the named sum
        ];
        let got = aggregate(&rows, 20);
        let n = &got[&7];
        assert_eq!(n.total, 100 * 1_048_576);
        assert_eq!(n.named_total, 90 * 1_048_576);
        assert_eq!(n.apps[0].0, "chrome.exe");
        assert!(!n.apps.iter().any(|a| a.0.starts_with("app id 1")));
        assert_eq!(got[&8].total, 5 * 1_048_576);
    }

    #[test]
    fn page_lines_add_up_and_escape_names() {
        let rows = vec![row(7, 1, "", 100, 50), row(7, 20, "<b>evil</b>.exe", 60, 50)];
        let nets = aggregate(&rows, 0);
        let names = BTreeMap::from([(7, "Hostel & Co".to_string())]);
        let shared = BTreeMap::from([(7, 25 * 1_048_576)]);
        let html = render(&nets, &names, &shared, 30);
        assert!(html.contains("Hostel &amp; Co"));
        assert!(!html.contains("<b>evil"));
        assert!(html.contains("Shared with other devices (this PC's hotspot)</td><td>25.0 MB"));
        assert!(html.contains("Not attributed to an app by Windows</td><td>15.0 MB"));
    }
}
