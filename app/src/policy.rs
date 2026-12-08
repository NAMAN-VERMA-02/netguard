//! Decides which running programs to block. Pure, so it's tested without Windows.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub struct Inputs<'a> {
    pub metered: bool,
    pub paused: bool,
    /// Full paths of running programs.
    pub running: &'a [PathBuf],
    pub foreground: Option<&'a Path>,
    /// File names from the config's block list.
    pub block_names: &'a [String],
}

pub fn apps_to_block(i: &Inputs) -> BTreeSet<PathBuf> {
    if !i.metered || i.paused {
        return BTreeSet::new();
    }
    let listed = |p: &Path| {
        let name = p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        i.block_names.iter().any(|b| b.eq_ignore_ascii_case(&name))
    };
    i.running
        .iter()
        .filter(|p| listed(p))
        .filter(|p| !i.foreground.is_some_and(|fg| same_app(p, fg)))
        .cloned()
        .collect()
}

/// A program counts as "in the foreground" when it is the foreground program or one of its helpers
/// installed beside it, e.g. Steam's window is steam.exe but its pages come from
/// Steam\bin\cef\...\steamwebhelper.exe. Never cut off what the user is looking at.
fn same_app(p: &Path, fg: &Path) -> bool {
    let lower = |x: &Path| x.to_string_lossy().to_lowercase();
    let (p, fg) = (PathBuf::from(lower(p)), PathBuf::from(lower(fg)));
    p == fg
        || fg.parent().is_some_and(|dir| p.starts_with(dir))
        || p.parent().is_some_and(|dir| fg.starts_with(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        vec!["steam.exe".into(), "steamwebhelper.exe".into(), "OneDrive.exe".into()]
    }

    fn running() -> Vec<PathBuf> {
        [
            r"C:\Program Files (x86)\Steam\steam.exe",
            r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe",
            r"C:\Users\n\AppData\Local\Microsoft\OneDrive\OneDrive.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        ]
        .map(PathBuf::from)
        .to_vec()
    }

    #[test]
    fn nothing_blocked_off_metered_or_paused() {
        let (r, n) = (running(), names());
        for (metered, paused) in [(false, false), (true, true), (false, true)] {
            let i = Inputs { metered, paused, running: &r, foreground: None, block_names: &n };
            assert!(apps_to_block(&i).is_empty());
        }
    }

    #[test]
    fn listed_apps_blocked_case_insensitive_unlisted_never() {
        let (r, n) = (running(), names());
        let got = apps_to_block(&Inputs { metered: true, paused: false, running: &r, foreground: None, block_names: &n });
        assert_eq!(got.len(), 3);
        assert!(!got.iter().any(|p| p.ends_with("chrome.exe")));
    }

    #[test]
    fn foreground_app_and_its_helpers_stay_online() {
        let (r, n) = (running(), names());
        let fg = PathBuf::from(r"C:\PROGRAM FILES (X86)\Steam\steam.exe");
        let got = apps_to_block(&Inputs { metered: true, paused: false, running: &r, foreground: Some(&fg), block_names: &n });
        assert_eq!(got.len(), 1, "only OneDrive stays blocked: {got:?}");
        assert!(got.iter().all(|p| p.ends_with("OneDrive.exe")));
    }
}
