//! Thin wrappers over the Windows APIs netguard reads. No policy here.
use std::path::PathBuf;
use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{ConvertInterfaceGuidToLuid, GetIfEntry2, MIB_IF_ROW2};
use windows::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::PWSTR;

/// The network Windows currently routes internet traffic through.
#[derive(Debug, Clone, PartialEq)]
pub struct Network {
    pub name: String,
    /// Windows' own verdict: NetworkCostType Fixed or Variable.
    pub metered: bool,
    /// The adapter, for reading its byte counters.
    pub luid: u64,
}

pub fn current_network() -> Option<Network> {
    let profile = NetworkInformation::GetInternetConnectionProfile().ok()?;
    let name = String::from_utf16_lossy(&profile.ProfileName().ok()?);
    let cost = profile.GetConnectionCost().ok()?.NetworkCostType().ok()?;
    let metered = cost == NetworkCostType::Fixed || cost == NetworkCostType::Variable;
    let guid = profile.NetworkAdapter().ok()?.NetworkAdapterId().ok()?;
    let mut luid = NET_LUID_LH::default();
    unsafe { ConvertInterfaceGuidToLuid(&guid, &mut luid) }.ok().ok()?;
    Some(Network { name, metered, luid: unsafe { luid.Value } })
}

/// Total bytes in + out on an adapter since it came up.
pub fn adapter_bytes(luid: u64) -> Option<u64> {
    let mut row = MIB_IF_ROW2::default();
    row.InterfaceLuid.Value = luid;
    unsafe { GetIfEntry2(&mut row) }.ok().ok()?;
    Some(row.InOctets + row.OutOctets)
}

fn process_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        ok.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

/// Full paths of running programs whose file name is in `names` (case-insensitive).
/// Only matching processes are opened, so this stays cheap enough to run every few seconds.
pub fn running_programs(names: &[String]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            let end = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let exe = String::from_utf16_lossy(&e.szExeFile[..end]);
            if names.iter().any(|n| n.eq_ignore_ascii_case(&exe)) {
                if let Some(p) = process_path(e.th32ProcessID) {
                    if !found.contains(&p) {
                        found.push(p);
                    }
                }
            }
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    found
}

pub fn foreground_program() -> Option<PathBuf> {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some(())?;
        process_path(pid)
    }
}
