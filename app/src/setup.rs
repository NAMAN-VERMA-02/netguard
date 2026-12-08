//! install / uninstall / selftest. Install registers a logon task with highest privileges, so the one
//! UAC prompt is at install time and netguard starts silently at every logon after that.
use crate::config::data_dir;
use crate::wfp::Blocker;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TASK: &str = "netguard";

fn install_dir() -> PathBuf {
    std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Program Files")).join("netguard")
}

fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd).args(args).creation_flags(CREATE_NO_WINDOW).output().map_err(|e| format!("{cmd}: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    if out.status.success() { Ok(text) } else { Err(format!("{cmd} {}: {}", args.join(" "), text.trim())) }
}

/// Task XML instead of plain `schtasks /SC ONLOGON`, because the defaults would stop netguard after
/// 3 days of uptime and refuse to start it on battery, which is exactly when a laptop is on a hotspot.
fn task_xml(exe: &str, user: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>netguard: keeps background apps off phone hotspots</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author"><Exec><Command>"{exe}"</Command></Exec></Actions>
</Task>"#,
        exe = esc(exe),
        user = esc(user)
    )
}

pub fn install() -> Result<String, String> {
    let dir = install_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    let target = dir.join("netguard.exe");
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if me != target {
        let _ = run("taskkill", &["/F", "/IM", "netguard.exe", "/FI", &format!("PID ne {}", std::process::id())]);
        std::fs::copy(&me, &target).map_err(|e| format!("copying to {}: {e}", target.display()))?;
    }
    let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
    let xml_path = std::env::temp_dir().join("netguard-task.xml");
    let xml: Vec<u8> = [0xFF, 0xFE].into_iter().chain(task_xml(&target.to_string_lossy(), &user).encode_utf16().flat_map(u16::to_le_bytes)).collect();
    std::fs::write(&xml_path, xml).map_err(|e| e.to_string())?;
    let made = run("schtasks", &["/Create", "/F", "/TN", TASK, "/XML", &xml_path.to_string_lossy()]);
    let _ = std::fs::remove_file(&xml_path);
    made?;
    run("schtasks", &["/Run", "/TN", TASK])?;
    Ok(format!("netguard is installed in {} and running in the tray. It starts at every logon.", dir.display()))
}

pub fn uninstall() -> Result<String, String> {
    let _ = run("schtasks", &["/End", "/TN", TASK]);
    let _ = run("schtasks", &["/Delete", "/F", "/TN", TASK]);
    // Killing the tray copy also drops every block it held: they live in its dynamic WFP session.
    let _ = run("taskkill", &["/F", "/IM", "netguard.exe", "/FI", &format!("PID ne {}", std::process::id())]);
    let _ = std::fs::remove_dir_all(data_dir());
    let dir = install_dir();
    let me = std::env::current_exe().unwrap_or_default();
    if me.starts_with(&dir) {
        // We are running from the folder we must delete: remove it after we exit.
        let _ = Command::new("cmd")
            .args(["/C", &format!("timeout /t 2 /nobreak >nul & rmdir /s /q \"{}\"", dir.display())])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    } else {
        let _ = std::fs::remove_dir_all(&dir);
    }
    Ok("netguard is removed: logon task, program folder, settings and usage data.".into())
}

fn http_code() -> String {
    run("curl.exe", &["-s", "-m", "8", "-o", "NUL", "-w", "%{http_code}", "http://www.msftconnecttest.com/connecttest.txt"])
        .unwrap_or_else(|e| e.rsplit(": ").next().unwrap_or("").trim().to_string())
}

/// Proves the blocker on this PC: blocks Windows' own curl.exe, then releases it.
pub fn selftest() -> Result<String, String> {
    let curl = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join(r"System32\curl.exe");
    let before = http_code();
    let mut blocker = Blocker::open()?;
    blocker.block(&curl)?;
    let during = http_code();
    drop(blocker); // closes the dynamic session: Windows removes the block
    let after = http_code();
    let pass = before == "200" && during != "200" && after == "200";
    let verdict = if pass { "PASS" } else { "FAIL" };
    let msg = format!("{verdict}: curl before block HTTP {before}, during {during}, after release {after} (expect 200, 000, 200)");
    if pass { Ok(msg) } else { Err(msg) }
}
