//! Settings in %ProgramData%\netguard\config.toml. Written with defaults on first run.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Program file names blocked while on a metered network, unless in the foreground.
    pub block_on_metered: Vec<String>,
    /// Daily data budget per metered network, in MB. 0 turns the budget off.
    pub daily_budget_mb: u64,
    /// Local hour (0-23) when the daily budget starts over.
    pub budget_reset_hour: u32,
    /// Network names to treat as metered even if Windows doesn't.
    pub always_metered: Vec<String>,
    /// Network names never treated as metered, even if Windows says so.
    pub never_metered: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            block_on_metered: [
                "steam.exe",
                "steamwebhelper.exe",
                "steamservice.exe",
                "EpicGamesLauncher.exe",
                "EpicWebHelper.exe",
                "OneDrive.exe",
                "Dropbox.exe",
                "GoogleDriveFS.exe",
                "Battle.net.exe",
                "upc.exe",
            ]
            .map(String::from)
            .to_vec(),
            daily_budget_mb: 1500,
            budget_reset_hour: 0,
            always_metered: vec![],
            never_metered: vec![],
        }
    }
}

impl Config {
    /// Loads the file, or writes and returns the defaults if it doesn't exist.
    /// A file that doesn't parse is reported and the defaults are used, so a typo never stops the guard.
    pub fn load_or_create(path: &Path) -> (Config, Option<String>) {
        match std::fs::read_to_string(path) {
            // Notepad and PowerShell 5 can save a UTF-8 BOM, which the TOML parser rejects.
            Ok(text) => match toml::from_str(text.trim_start_matches('\u{feff}')) {
                Ok(c) => (c, None),
                Err(e) => (Config::default(), Some(format!("config.toml has an error, using defaults: {e}"))),
            },
            Err(_) => {
                let c = Config::default();
                let body = format!("{HEADER}{}", toml::to_string_pretty(&c).unwrap_or_default());
                let _ = std::fs::write(path, body);
                (c, None)
            }
        }
    }

    pub fn is_metered(&self, network: &str, windows_says_metered: bool) -> bool {
        let named = |list: &[String]| list.iter().any(|n| n.eq_ignore_ascii_case(network));
        if named(&self.never_metered) {
            false
        } else {
            windows_says_metered || named(&self.always_metered)
        }
    }
}

const HEADER: &str = "# netguard settings. Changes apply after \"Reload settings\" in the tray menu or a restart.\n\
# block_on_metered: program file names cut off from the internet on metered networks (phone hotspots).\n\
# A program you bring to the front is never blocked.\n\n";

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("netguard")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metered_overrides() {
        let c = Config { always_metered: vec!["moto".into()], never_metered: vec!["Office".into()], ..Config::default() };
        assert!(c.is_metered("moto", false));
        assert!(c.is_metered("MOTO", false));
        assert!(!c.is_metered("office", true));
        assert!(c.is_metered("other", true));
        assert!(!c.is_metered("other", false));
    }

    #[test]
    fn defaults_round_trip_and_partial_file() {
        let c = Config::default();
        let back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        let partial: Config = toml::from_str("daily_budget_mb = 800").unwrap();
        assert_eq!(partial.daily_budget_mb, 800);
        assert_eq!(partial.block_on_metered, Config::default().block_on_metered);
    }

    #[test]
    fn file_with_bom_loads_and_bad_file_falls_back() {
        let dir = std::env::temp_dir().join(format!("netguard-cfg-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "\u{feff}daily_budget_mb = 900\n").unwrap();
        assert_eq!(Config::load_or_create(&path), (Config { daily_budget_mb: 900, ..Config::default() }, None));
        std::fs::write(&path, "daily_budget_mb = [oops").unwrap();
        let (c, err) = Config::load_or_create(&path);
        assert_eq!(c, Config::default());
        assert!(err.is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
