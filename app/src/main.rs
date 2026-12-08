#![windows_subsystem = "windows"]
//! netguard tray app. `netguard` runs the guard; `install`, `uninstall`, `selftest`, `report` are one-shot commands.
use netguard::budget::{self, Alert, Budget};
use netguard::config::{Config, data_dir};
use netguard::{policy, report, setup, wfp::Blocker, win};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MB_ICONINFORMATION, MB_OK, MSG, MessageBoxW, PostQuitMessage, SetTimer,
    TranslateMessage, WM_TIMER,
};
use windows::core::{HSTRING, w};

const TICK_MS: u32 = 2000;

fn log(line: &str) {
    let path = data_dir().join("netguard.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1_048_576) {
        let _ = std::fs::remove_file(&path); // shortcut: keeps at most ~1 MB, no rotation history
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {line}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }
}

fn notify(title: &str, text: &str) {
    // shortcut: borrows PowerShell's app id, so toasts say "Windows PowerShell"; a registered AUMID needs an installer.
    use tauri_winrt_notification::Toast;
    let _ = Toast::new(Toast::POWERSHELL_APP_ID).title(title).text1(text).show();
}

/// Prints to the terminal that started us, or shows a message box when there is none (double-click, elevation).
fn tell(msg: &str) {
    log(msg);
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok() {
        println!("{msg}");
    } else {
        unsafe { MessageBoxW(None, &HSTRING::from(msg), w!("netguard"), MB_OK | MB_ICONINFORMATION) };
    }
}

fn open_page(page: &std::path::Path) {
    // explorer.exe hands the page to the default browser as the normal (non-admin) user.
    let _ = std::process::Command::new("explorer.exe").arg(page).spawn();
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Normal,
    Guarding,
    Paused,
    OverBudget,
}

fn icon(look: Look) -> Icon {
    let (r, g, b) = match look {
        Look::Normal => (46, 160, 67),
        Look::Guarding => (219, 143, 0),
        Look::Paused => (140, 140, 140),
        Look::OverBudget => (207, 34, 46),
    };
    let size = 32u32;
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let d = (dx * dx + dy * dy).sqrt();
            let a = ((14.5 - d).clamp(0.0, 1.0) * 255.0) as u8; // anti-aliased disc
            px.extend_from_slice(&[r, g, b, a]);
        }
    }
    Icon::from_rgba(px, size, size).expect("valid icon")
}

struct App {
    cfg: Config,
    blocker: Blocker,
    budget: Budget,
    /// (adapter, its byte counter) at the last tick.
    last_counter: Option<(u64, u64)>,
    paused_until: Option<Instant>,
    reported_errors: BTreeSet<String>,
    last_save: Instant,
    tray: TrayIcon,
    status: MenuItem,
    usage: MenuItem,
    pause: MenuItem,
    settings: MenuItem,
    reload: MenuItem,
    quit: MenuItem,
    look: Look,
    status_text: String,
    report_busy: Arc<AtomicBool>,
}

impl App {
    fn budget_path() -> PathBuf {
        data_dir().join("budget.json")
    }

    fn tick(&mut self) {
        if self.paused_until.is_some_and(|t| Instant::now() >= t) {
            self.paused_until = None;
            self.pause.set_text("Pause blocking for 1 hour");
        }
        let paused = self.paused_until.is_some();
        let net = win::current_network();
        let metered = net.as_ref().is_some_and(|n| self.cfg.is_metered(&n.name, n.metered));

        let running = if metered && !paused { win::running_programs(&self.cfg.block_on_metered) } else { vec![] };
        let fg = win::foreground_program();
        let want = policy::apps_to_block(&policy::Inputs {
            metered,
            paused,
            running: &running,
            foreground: fg.as_deref(),
            block_names: &self.cfg.block_on_metered,
        });
        for err in self.blocker.sync(&want) {
            if self.reported_errors.insert(err.clone()) {
                log(&format!("could not block {err}"));
            }
        }

        // Budget: count the adapter's bytes while on a metered network.
        let mut used_mb = None;
        if let Some(n) = &net {
            if let Some(now) = win::adapter_bytes(n.luid) {
                let delta = match self.last_counter {
                    Some((luid, prev)) if luid == n.luid => budget::counter_delta(prev, now),
                    _ => 0, // new adapter: start a fresh baseline
                };
                self.last_counter = Some((n.luid, now));
                if metered {
                    let day = budget::day_key(chrono::Local::now().naive_local(), self.cfg.budget_reset_hour);
                    match self.budget.add(&day, &n.name, delta, self.cfg.daily_budget_mb) {
                        Some(Alert::Warning { network, used_mb, budget_mb }) => notify(
                            "70% of today's data budget used",
                            &format!("{used_mb} of {budget_mb} MB on {network}."),
                        ),
                        Some(Alert::Reached { network, used_mb, budget_mb }) => notify(
                            "Today's data budget is used up",
                            &format!("{used_mb} MB on {network} (budget {budget_mb} MB). Background apps stay blocked."),
                        ),
                        None => {}
                    }
                    used_mb = Some(self.budget.used_mb(&n.name));
                }
            }
        }
        if self.last_save.elapsed() > Duration::from_secs(60) {
            let _ = self.budget.save(&Self::budget_path());
            self.last_save = Instant::now();
        }

        let over = used_mb.is_some_and(|u| self.cfg.daily_budget_mb > 0 && u >= self.cfg.daily_budget_mb);
        let look = match (paused, metered, over) {
            (true, _, _) => Look::Paused,
            (_, true, true) => Look::OverBudget,
            (_, true, false) => Look::Guarding,
            _ => Look::Normal,
        };
        let text = match (&net, metered) {
            (None, _) => "No internet connection".to_string(),
            (Some(n), false) => format!("{}: not metered, nothing blocked", n.name),
            (Some(n), true) => {
                let budget = if self.cfg.daily_budget_mb > 0 {
                    format!(", {} / {} MB today", used_mb.unwrap_or(0), self.cfg.daily_budget_mb)
                } else {
                    String::new()
                };
                let state = if paused { "paused".to_string() } else { format!("{} app(s) blocked", want.len()) };
                format!("{}: metered, {state}{budget}", n.name)
            }
        };
        if look != self.look {
            let _ = self.tray.set_icon(Some(icon(look)));
            self.look = look;
        }
        if text != self.status_text {
            self.status.set_text(&text);
            let _ = self.tray.set_tooltip(Some(format!("netguard\n{text}")));
            self.status_text = text;
        }
    }

    /// Returns false when the user chose Quit.
    fn on_menu(&mut self, ev: MenuEvent) -> bool {
        if ev.id == *self.quit.id() {
            return false;
        } else if ev.id == *self.pause.id() {
            if self.paused_until.is_some() {
                self.paused_until = None;
                self.pause.set_text("Pause blocking for 1 hour");
            } else {
                self.paused_until = Some(Instant::now() + Duration::from_secs(3600));
                self.pause.set_text("Resume blocking now");
            }
            self.tick();
        } else if ev.id == *self.settings.id() {
            let _ = std::process::Command::new("notepad.exe").arg(data_dir().join("config.toml")).spawn();
        } else if ev.id == *self.reload.id() {
            let (cfg, err) = Config::load_or_create(&data_dir().join("config.toml"));
            self.cfg = cfg;
            self.reported_errors.clear();
            if let Some(e) = err {
                notify("netguard settings", &e);
            }
            self.tick();
        } else if ev.id == *self.usage.id() && !self.report_busy.swap(true, Ordering::SeqCst) {
            let busy = self.report_busy.clone();
            std::thread::spawn(move || {
                match report::build(&data_dir(), 30) {
                    Ok(page) => open_page(&page),
                    Err(e) => {
                        log(&format!("usage page: {e}"));
                        notify("Couldn't build the usage page", &e);
                    }
                }
                busy.store(false, Ordering::SeqCst);
            });
        }
        true
    }
}

fn run_guard() -> Result<(), String> {
    // One copy at a time; a second launch just exits.
    let _mutex = unsafe { CreateMutexW(None, false, w!("Global\\netguard-tray")) }.map_err(|e| e.to_string())?;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Ok(());
    }
    std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    let (cfg, cfg_err) = Config::load_or_create(&data_dir().join("config.toml"));
    if let Some(e) = &cfg_err {
        log(e);
    }
    let blocker = Blocker::open()?;

    let status = MenuItem::new("Starting...", false, None);
    let usage = MenuItem::new("Show data use (last 30 days)", true, None);
    let pause = MenuItem::new("Pause blocking for 1 hour", true, None);
    let settings = MenuItem::new("Open settings", true, None);
    let reload = MenuItem::new("Reload settings", true, None);
    let quit = MenuItem::new("Quit netguard", true, None);
    let menu = Menu::new();
    let sep = PredefinedMenuItem::separator();
    menu.append_items(&[&status, &sep, &usage, &pause, &settings, &reload, &PredefinedMenuItem::separator(), &quit])
        .map_err(|e| e.to_string())?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("netguard")
        .with_icon(icon(Look::Normal))
        .build()
        .map_err(|e| e.to_string())?;

    let mut app = App {
        cfg,
        blocker,
        budget: Budget::load(&App::budget_path()),
        last_counter: None,
        paused_until: None,
        reported_errors: BTreeSet::new(),
        last_save: Instant::now(),
        tray,
        status,
        usage,
        pause,
        settings,
        reload,
        quit,
        look: Look::Normal,
        status_text: String::new(),
        report_busy: Arc::new(AtomicBool::new(false)),
    };
    log("started");
    app.tick();

    unsafe {
        SetTimer(None, 1, TICK_MS, None);
        let mut msg = MSG::default();
        'outer: while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if msg.message == WM_TIMER {
                app.tick();
            }
            while let Ok(ev) = MenuEvent::receiver().try_recv() {
                if !app.on_menu(ev) {
                    PostQuitMessage(0);
                    break 'outer;
                }
            }
        }
    }
    let _ = app.budget.save(&App::budget_path());
    log("stopped; all blocks released");
    Ok(()) // dropping `app` closes the WFP session, which removes every block
}

fn main() {
    let cmd = std::env::args().nth(1).unwrap_or_default();
    let result = match cmd.as_str() {
        "" => run_guard().map(|_| String::new()),
        "install" => setup::install(),
        "uninstall" => setup::uninstall(),
        "selftest" => setup::selftest(),
        "report" => {
            let _ = std::fs::create_dir_all(data_dir());
            report::build(&data_dir(), 30).map(|p| {
                open_page(&p);
                format!("Usage page: {}", p.display())
            })
        }
        other => Err(format!("unknown command '{other}'. Use: install, uninstall, selftest, report, or no command to run.")),
    };
    match result {
        Ok(msg) if !msg.is_empty() => tell(&msg),
        Ok(_) => {}
        Err(e) => tell(&format!("netguard: {e}")),
    }
}
