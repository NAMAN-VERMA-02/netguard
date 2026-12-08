//! Per-program internet blocks through the Windows Filtering Platform.
//! The engine session is DYNAMIC: Windows deletes every filter we added the moment this process
//! exits or crashes, so netguard can never leave anyone offline (proven in phase0, test c).
//! Needs admin.
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WindowsFilteringPlatform::*;
use windows::core::{GUID, HSTRING, PWSTR};

const RPC_C_AUTHN_WINNT: u32 = 10;

pub struct Blocker {
    engine: HANDLE,
    /// Program -> its filter ids (one for IPv4, one for IPv6).
    filters: HashMap<PathBuf, Vec<u64>>,
}

fn check(rc: u32, what: &str) -> Result<(), String> {
    if rc == 0 { Ok(()) } else { Err(format!("{what} failed: 0x{rc:08X}")) }
}

impl Blocker {
    pub fn open() -> Result<Blocker, String> {
        let session = FWPM_SESSION0 { flags: FWPM_SESSION_FLAG_DYNAMIC, ..Default::default() };
        let mut engine = HANDLE::default();
        check(
            unsafe { FwpmEngineOpen0(None, RPC_C_AUTHN_WINNT, None, Some(&session), &mut engine) },
            "opening the Windows Filtering Platform (is netguard running as admin?)",
        )?;
        Ok(Blocker { engine, filters: HashMap::new() })
    }

    pub fn blocked(&self) -> impl Iterator<Item = &PathBuf> {
        self.filters.keys()
    }

    /// Makes the set of blocked programs exactly `want`. Returns one message per program it couldn't block.
    pub fn sync(&mut self, want: &BTreeSet<PathBuf>) -> Vec<String> {
        let stale: Vec<PathBuf> = self.filters.keys().filter(|p| !want.contains(*p)).cloned().collect();
        for p in stale {
            self.unblock(&p);
        }
        let new: Vec<&PathBuf> = want.iter().filter(|p| !self.filters.contains_key(*p)).collect();
        new.into_iter().filter_map(|p| self.block(p).err().map(|e| format!("{}: {e}", p.display()))).collect()
    }

    pub fn block(&mut self, program: &Path) -> Result<(), String> {
        let mut app_id: *mut FWP_BYTE_BLOB = std::ptr::null_mut();
        check(
            unsafe { FwpmGetAppIdFromFileName0(&HSTRING::from(program.as_os_str()), &mut app_id) },
            "looking up the program",
        )?;
        let condition = FWPM_FILTER_CONDITION0 {
            fieldKey: FWPM_CONDITION_ALE_APP_ID,
            matchType: FWP_MATCH_EQUAL,
            conditionValue: FWP_CONDITION_VALUE0 {
                r#type: FWP_BYTE_BLOB_TYPE,
                Anonymous: FWP_CONDITION_VALUE0_0 { byteBlob: app_id },
            },
        };
        let mut name: Vec<u16> = "netguard: blocked on metered network\0".encode_utf16().collect();
        let mut ids = Vec::new();
        let mut result = Ok(());
        // ALE connect layers: new outbound connections. Connections opened before the block keep
        // running until they close; netguard re-checks every 2 s, so that window is short.
        for layer in [FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6] {
            let filter = FWPM_FILTER0 {
                displayData: FWPM_DISPLAY_DATA0 { name: PWSTR(name.as_mut_ptr()), description: PWSTR::null() },
                layerKey: layer,
                subLayerKey: GUID::zeroed(),
                weight: FWP_VALUE0 { r#type: FWP_EMPTY, ..Default::default() },
                numFilterConditions: 1,
                filterCondition: &condition as *const _ as *mut _,
                action: FWPM_ACTION0 { r#type: FWP_ACTION_BLOCK, ..Default::default() },
                ..Default::default()
            };
            let mut id = 0u64;
            if let Err(e) = check(unsafe { FwpmFilterAdd0(self.engine, &filter, None, Some(&mut id)) }, "adding a block") {
                result = Err(e);
                break;
            }
            ids.push(id);
        }
        unsafe { FwpmFreeMemory0(&mut app_id as *mut _ as *mut *mut core::ffi::c_void) };
        if result.is_err() {
            for id in ids {
                unsafe { FwpmFilterDeleteById0(self.engine, id) };
            }
            return result;
        }
        self.filters.insert(program.to_path_buf(), ids);
        Ok(())
    }

    pub fn unblock(&mut self, program: &Path) {
        for id in self.filters.remove(program).unwrap_or_default() {
            unsafe { FwpmFilterDeleteById0(self.engine, id) };
        }
    }
}

impl Drop for Blocker {
    fn drop(&mut self) {
        // Closing a dynamic session deletes all its filters.
        unsafe { FwpmEngineClose0(self.engine) };
    }
}
