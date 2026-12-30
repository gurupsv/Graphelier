//! A newer version of Graphelier: asks GitHub for the latest release (once a day, or on a click) and, on a click only, gets
//! the macOS installer, checks it and opens it. Once the new version is installed, Graphelier restarts with it. Elsewhere, and in
//! a build that is not an installed app, the user is sent to the release page. The system's `curl` does the requests, so no HTTP crate is needed. Tests never start one.

use std::cmp::Ordering;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};

use egui::{Context, RichText, Ui};

use crate::app::App;
use crate::brand::APP_VERSION;
use crate::json::{self, Value};
use crate::theme::*;
use crate::ui_kit as kit;

const REPO: &str = "gurupsv/Graphelier";
const DAY: u64 = 24 * 3600;
/// Seconds before the daily check is tried again after one that failed (no network, say).
const RETRY: f64 = 3600.0;
/// An installer larger than this is not ours.
const MAX_BYTES: u64 = 300_000_000;
/// Where the installer puts the app (`build_production.sh`, `package_pkg`), wherever this program runs from.
const INSTALLED_APP: &str = "/Applications/Graphelier.app";
/// `graphlr --reopen N PATH...` opens these workflows with number N (from 0) in front: how a restart gets its tabs back.
const REOPEN: &str = "--reopen";
/// What the new version is started with. Set when the window has closed for a restart.
static RESTART: OnceLock<Vec<OsString>> = OnceLock::new();

#[derive(Debug, Clone, PartialEq)]
struct Asset {
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Debug, Clone, PartialEq)]
struct Release {
    version: String,
    installer: Option<Asset>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Job {
    /// `asked`: the user clicked, so a failure is shown.
    Check { asked: bool },
    Install,
}

#[derive(Debug, PartialEq)]
enum Done {
    /// The latest version there is.
    Latest(String),
    /// The installer of this version is open.
    Opened(String),
}

#[derive(Default)]
pub struct State {
    job: Option<(Job, Receiver<Result<Done, String>>)>,
    error: Option<String>,
    opened: Option<String>,
    /// Answers once the version in `opened` is installed. The thread behind it ends when the `Arc` is gone.
    waiting: Option<(Receiver<()>, Arc<()>)>,
    /// This version is installed, and this older program still runs.
    installed: Option<String>,
    /// The window is closing to start the installed version.
    restart: bool,
    /// When the daily check is next looked at, in seconds of the window's clock.
    next_look: f64,
}

// ---- versions ----------------------------------------------------------------------------------------

/// `1.2.3` or `1.2.3-beta.1`, as `build_production.sh` accepts it. It goes into file names and addresses, so nothing else.
fn valid(version: &str) -> bool {
    let (core, pre) = version.split_once('-').map_or((version, None), |(c, p)| (c, Some(p)));
    let numbers: Vec<&str> = core.split('.').collect();
    numbers.len() == 3
        && numbers.iter().all(|n| !n.is_empty() && n.len() <= 9 && n.bytes().all(|b| b.is_ascii_digit()))
        && pre.is_none_or(|p| !p.is_empty() && p.len() <= 40 && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.'))
}

/// The order of two valid versions: `1.10.0` after `1.9.0`, and `1.0.0` after `1.0.0-beta.2`.
fn order(a: &str, b: &str) -> Ordering {
    let parts = |v: &str| {
        let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p)));
        (core.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u64>>(), pre.map(str::to_string))
    };
    let ((ca, pa), (cb, pb)) = (parts(a), parts(b));
    ca.cmp(&cb).then_with(|| match (pa, pb) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => {
            let (mut x, mut y) = (x.split('.'), y.split('.'));
            loop {
                let o = match (x.next(), y.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => Ordering::Less,
                    (Some(_), None) => Ordering::Greater,
                    (Some(p), Some(q)) => match (p.parse::<u64>(), q.parse::<u64>()) {
                        (Ok(p), Ok(q)) => p.cmp(&q),
                        (Ok(_), Err(_)) => Ordering::Less,
                        (Err(_), Ok(_)) => Ordering::Greater,
                        _ => p.cmp(q),
                    },
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
        }
    })
}

fn newer(version: &str, than: &str) -> bool {
    valid(version) && valid(than) && order(version, than) == Ordering::Greater
}

fn page(version: &str) -> String {
    format!("https://github.com/{REPO}/releases/tag/v{version}")
}

// ---- the release -------------------------------------------------------------------------------------

/// The endings of the installers that fit this computer, the best first. Only macOS has installers.
fn installers(os: &str, arch: &str) -> &'static [&'static str] {
    match (os, arch) {
        ("macos", "aarch64") => &["macos-arm64.pkg", "macos-universal.pkg"],
        ("macos", "x86_64") => &["macos-x64.pkg", "macos-universal.pkg"],
        _ => &[],
    }
}

/// What GitHub says about the latest release. A file counts only at the address this repository's releases have, and only
/// with a SHA-256 to check it against.
fn read_release(v: &Value, kinds: &[&str]) -> Result<Release, String> {
    let tag = v.s("tag_name");
    let version = tag.strip_prefix('v').unwrap_or(&tag).to_string();
    if !valid(&version) {
        return Err("GitHub's answer names no version".into());
    }
    let assets = v.get("assets").map_or(&[][..], Value::arr);
    let installer = kinds.iter().find_map(|kind| {
        let name = format!("Graphelier-{version}-{kind}");
        let a = assets.iter().find(|a| a.s("name") == name)?;
        let url = format!("https://github.com/{REPO}/releases/download/{tag}/{name}");
        let sha256 = a.s("digest").strip_prefix("sha256:")?.to_ascii_lowercase();
        let size = a.get("size").and_then(Value::num)? as u64;
        let sound = a.s("browser_download_url") == url && sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()) && (1..=MAX_BYTES).contains(&size);
        sound.then_some(Asset { url, size, sha256 })
    });
    Ok(Release { version, installer })
}

/// `curl` with https only. `-q` skips the user's `.curlrc`, which could turn certificate checks off; a proxy set in the
/// environment still counts.
fn curl() -> Command {
    let program = if cfg!(target_os = "macos") { "/usr/bin/curl" } else { "curl" };
    let mut c = Command::new(program);
    c.args(["-q", "--silent", "--show-error", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "15"]).stdin(Stdio::null());
    c
}

fn run(mut c: Command, what: &str) -> Result<Vec<u8>, String> {
    let out = c.output().map_err(|e| format!("{what}: {e}"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let why = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no reason given").trim().to_string();
    Err(format!("{what}: {why}"))
}

fn latest() -> Result<Release, String> {
    let mut c = curl();
    c.args(["--max-time", "30", "--max-filesize", "5000000", "--header", "Accept: application/vnd.github+json"]).arg(format!("https://api.github.com/repos/{REPO}/releases/latest"));
    let text = run(c, "couldn't ask GitHub")?;
    let v = json::parse(&String::from_utf8_lossy(&text)).map_err(|_| "couldn't read GitHub's answer".to_string())?;
    read_release(&v, installers(std::env::consts::OS, std::env::consts::ARCH))
}

// ---- the installer -----------------------------------------------------------------------------------

/// Whether this program runs from an app bundle: a build from source is not something to install over.
fn in_app_bundle(exe: &Path) -> bool {
    let parent = |p: &Path, name: &str| p.parent().filter(|d| d.file_name().is_some_and(|n| n == name)).map(Path::to_path_buf);
    let bundle = parent(exe, "MacOS").and_then(|d| parent(&d, "Contents")).and_then(|d| d.parent().map(Path::to_path_buf));
    bundle.is_some_and(|b| b.extension().is_some_and(|e| e == "app"))
}

/// Whether the Update button can open an installer here (else it opens the release page).
fn can_install() -> bool {
    cfg!(target_os = "macos") && std::env::current_exe().is_ok_and(|e| in_app_bundle(&e))
}

/// Where a downloaded installer is kept until the update is in.
pub fn updates_dir() -> Option<PathBuf> {
    crate::config::config_dir().map(|d| d.join("updates"))
}

/// Remove the installers of earlier updates. Nothing else in the folder is touched.
fn remove_old(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if name.starts_with("Graphelier-") && (name.ends_with(".pkg") || name.ends_with(".part")) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

fn sha256(file: &Path) -> Result<String, String> {
    let mut c = Command::new("/usr/bin/shasum");
    c.args(["-a", "256", "-b"]).arg(file).stdin(Stdio::null());
    let out = run(c, "couldn't check the download")?;
    Ok(String::from_utf8_lossy(&out).split_whitespace().next().unwrap_or_default().trim_start_matches('\\').to_ascii_lowercase())
}

/// Give the finished download its name, if it is the file the release names. Otherwise it is removed.
fn accept(part: &Path, asset: &Asset, dest: &Path) -> Result<(), String> {
    let check = || -> Result<(), String> {
        let size = std::fs::metadata(part).map_err(|e| format!("couldn't read the download: {e}"))?.len();
        if size != asset.size || sha256(part)? != asset.sha256 {
            return Err("the download is not the file the release names, so it was removed. Try again".into());
        }
        std::fs::rename(part, dest).map_err(|e| format!("couldn't keep the download: {e}"))
    };
    let result = check();
    if result.is_err() {
        let _ = std::fs::remove_file(part);
    }
    result
}

fn download(asset: &Asset, version: &str, dir: &Path) -> Result<PathBuf, String> {
    crate::safefs::private_dir(dir).map_err(|e| format!("couldn't make the folder {}: {e}", dir.display()))?;
    remove_old(dir);
    let (part, dest) = (dir.join(format!("Graphelier-{version}.part")), dir.join(format!("Graphelier-{version}.pkg")));
    let mut c = curl();
    c.args(["--max-time", "1800", "--speed-limit", "1000", "--speed-time", "60", "--max-filesize", &asset.size.to_string(), "--output"]).arg(&part).arg(&asset.url);
    if let Err(e) = run(c, "couldn't download the update") {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    accept(&part, asset, &dest)?;
    Ok(dest)
}

fn check() -> Result<Done, String> {
    let r = latest()?;
    if !newer(&r.version, APP_VERSION) {
        if let Some(d) = updates_dir() {
            remove_old(&d);
        }
    }
    Ok(Done::Latest(r.version))
}

fn install() -> Result<Done, String> {
    let r = latest()?;
    if !newer(&r.version, APP_VERSION) {
        return Ok(Done::Latest(r.version));
    }
    let asset = r.installer.ok_or_else(|| format!("version {} has no installer for this Mac. Use the release page", r.version))?;
    let dir = updates_dir().ok_or("no settings folder on this system to download into")?;
    let pkg = download(&asset, &r.version, &dir)?;
    let mut c = Command::new("/usr/bin/open");
    c.arg(&pkg).stdin(Stdio::null());
    run(c, "couldn't open the installer")?;
    Ok(Done::Opened(r.version))
}

// ---- the restart -------------------------------------------------------------------------------------

/// The version in an app's `Info.plist`, which `build_production.sh` writes as XML.
fn bundle_version(app: &Path) -> Option<String> {
    let text = std::fs::read_to_string(app.join("Contents/Info.plist")).ok()?;
    let value = text.split_once("<key>CFBundleShortVersionString</key>")?.1.trim_start().strip_prefix("<string>")?;
    Some(value.split_once("</string>")?.0.trim().to_string())
}

/// Whether `version` is completely in place: a half-copied app has no valid signature.
fn is_installed(app: &Path, version: &str) -> bool {
    bundle_version(app).as_deref() == Some(version)
        && Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(app).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// Tells when the installer is done, and wakes the window, which may be hidden behind the installer.
fn wait_for(app: PathBuf, version: String, ctx: Context) -> (Receiver<()>, Arc<()>) {
    let ((tx, rx), wanted) = (channel(), Arc::new(()));
    let still = Arc::downgrade(&wanted);
    std::thread::spawn(move || {
        while still.strong_count() > 0 {
            if is_installed(&app, &version) {
                let _ = tx.send(());
                ctx.request_repaint();
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
    (rx, wanted)
}

/// The workflows a restart asked for, and which one was in front. `None` for any other command line.
pub fn reopen_args(args: &[OsString]) -> Option<(usize, &[OsString])> {
    let (flag, rest) = (args.get(1)?, args.get(2..)?);
    (flag == REOPEN).then(|| rest.split_first().map_or((0, rest), |(n, paths)| (n.to_str().and_then(|n| n.parse().ok()).unwrap_or(0), paths)))
}

/// The last thing this program does: start the installed version, if the window closed for that.
pub fn relaunch() {
    let Some(args) = RESTART.get() else { return };
    // `-n`: this program is still running, and without it macOS would only bring it to the front
    let started = Command::new("/usr/bin/open").args(["-n", INSTALLED_APP, "--args"]).args(args).stdin(Stdio::null()).status();
    if !started.is_ok_and(|s| s.success()) {
        eprintln!("error: couldn't start {INSTALLED_APP}. Open it yourself");
    }
}

// ---- the app -----------------------------------------------------------------------------------------

/// Whether a day has passed since `checked` (seconds since 1970). A time in the future is a clock that was wrong.
fn due(checked: u64, now: u64) -> bool {
    checked > now || now - checked >= DAY
}

/// `GRAPHLR_UPDATE_CHECK=0` turns the daily check off, whatever the switch says (for computers someone else manages).
fn turned_off(value: Option<String>) -> bool {
    value.is_some_and(|v| v.trim() == "0")
}

fn ago(checked: u64, now: u64) -> String {
    let n = |n: u64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    match now.saturating_sub(checked) {
        s if s < 60 => "just now".into(),
        s if s < 3600 => n(s / 60, "minute"),
        s if s < DAY => n(s / 3600, "hour"),
        s => n(s / DAY, "day"),
    }
}

impl App {
    /// The newer version the last check found, while this program is older.
    pub fn update_found(&self) -> Option<&str> {
        Some(self.config.update_latest.as_str()).filter(|v| newer(v, APP_VERSION))
    }

    fn start_update_job(&mut self, job: Job) {
        if self.update.job.is_some() {
            return;
        }
        let (tx, rx) = channel();
        self.update.job = Some((job, rx));
        self.update.error = None;
        self.update.opened = None;
        self.update.waiting = None;
        if cfg!(test) {
            std::mem::forget(tx); // tests stay offline: the job never answers
            return;
        }
        std::thread::spawn(move || {
            let _ = tx.send(if job == Job::Install { install() } else { check() });
        });
    }

    fn update_job_done(&mut self, job: Job, result: Result<Done, String>, now: f64) {
        match result {
            Ok(done) => {
                let version = match done {
                    Done::Latest(v) => v,
                    Done::Opened(v) => {
                        self.update.opened = Some(v.clone());
                        v
                    }
                };
                self.config.update_latest = version;
                self.config.update_checked = crate::history::unix_now();
                self.save_config(now);
            }
            // nobody asked for the daily check, so its failure is not worth a message
            Err(e) if job != (Job::Check { asked: false }) => self.update.error = Some(e),
            Err(_) => {}
        }
    }

    /// Why Graphelier does not restart without being asked.
    fn restart_waits_for(&self) -> Option<&'static str> {
        if (0..self.doc_count()).any(|i| self.doc_running(i)) {
            Some("A run is in progress, and a restart would stop it.")
        } else if (0..self.doc_count()).any(|i| self.doc_title(i).1) {
            Some("Save your work first.")
        } else {
            None
        }
    }

    /// Close the window like Quit does (unsaved work is asked about), then start the installed version.
    fn restart(&mut self, ctx: &Context) {
        self.update.restart = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Whether the window is closing for a restart; words the question about unsaved work.
    pub fn restarting(&self) -> bool {
        self.update.restart
    }

    pub fn cancel_restart(&mut self) {
        self.update.restart = false;
    }

    /// The version that is installed and waits for a restart.
    pub fn update_installed(&self) -> Option<&str> {
        self.update.installed.as_deref()
    }

    /// The window has closed: keep what `relaunch` needs.
    pub fn remember_restart(&self) {
        if self.update.restart {
            let _ = RESTART.set(self.reopen_list());
        }
    }

    fn reopen_list(&self) -> Vec<OsString> {
        let (mut front, mut paths) = (0, vec![]);
        for i in 0..self.doc_count() {
            if let Some(p) = self.doc_path(i) {
                if i == self.active {
                    front = paths.len();
                }
                paths.push(std::path::absolute(&p).unwrap_or(p).into_os_string());
            }
        }
        [REOPEN.into(), front.to_string().into()].into_iter().chain(paths).collect()
    }

    /// Open what an earlier version had open before it restarted.
    pub fn reopen(&mut self, front: usize, paths: &[OsString], now: f64) {
        for p in paths.iter().map(Path::new).filter(|p| p.exists()) {
            self.import_file(p, now);
        }
        if let Some(i) = paths.get(front).and_then(|p| self.find_doc_by_path(Path::new(p))) {
            self.switch_to(i);
        }
        self.show_toast(format!("Graphelier {APP_VERSION} is installed"), now);
    }

    /// As if the installer of `version` had been opened and has finished.
    #[cfg(test)]
    pub fn installed_for_test(&mut self, version: &str, ctx: &Context) {
        let (tx, rx) = channel();
        self.update.opened = Some(version.into());
        self.update.waiting = Some((rx, Arc::new(())));
        self.poll_update(ctx, 1.0);
        assert!(self.update.opened.is_some() && self.update.installed.is_none(), "nothing happens before the installer is done");
        tx.send(()).unwrap();
        self.poll_update(ctx, 1.0);
    }

    fn update_is_installed(&mut self, ctx: &Context, now: f64) {
        self.update.waiting = None;
        let Some(version) = self.update.opened.take() else { return };
        match self.restart_waits_for() {
            None => self.restart(ctx),
            Some(why) => self.show_toast(format!("Graphelier {version} is installed. {why} Then restart in Settings > General"), now),
        }
        self.update.installed = Some(version);
    }

    /// Every frame, also while the window is hidden (behind the installer, say): take the answer of a running check or
    /// download, restart when the installer is done, and start the daily check when it is due.
    pub fn poll_update(&mut self, ctx: &Context, now: f64) {
        match (&self.update.opened, &self.update.waiting) {
            (Some(v), None) if !cfg!(test) => self.update.waiting = Some(wait_for(INSTALLED_APP.into(), v.clone(), ctx.clone())),
            (Some(_), Some((rx, _))) if rx.try_recv().is_ok() => self.update_is_installed(ctx, now),
            _ => {}
        }
        if let Some((job, rx)) = &self.update.job {
            let (job, answer) = (*job, rx.try_recv());
            let result = match answer {
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(250));
                    return;
                }
                Ok(r) => r,
                Err(TryRecvError::Disconnected) => Err("the check stopped unexpectedly".into()),
            };
            self.update.job = None;
            self.update_job_done(job, result, now);
            ctx.request_repaint(); // the next look starts to wait for the installer
            return;
        }
        if now < self.update.next_look || cfg!(test) {
            return;
        }
        self.update.next_look = now + 60.0;
        if self.config.update_auto && !turned_off(crate::brand::shell("GRAPHLR_UPDATE_CHECK")) && due(self.config.update_checked, crate::history::unix_now()) {
            self.update.next_look = now + RETRY;
            self.start_update_job(Job::Check { asked: false });
        }
    }

    /// Settings > General: what the last check found, the buttons and the daily switch.
    pub fn updates_section(&mut self, ui: &mut Ui, now: f64) {
        let found = self.update_found().map(str::to_string);
        let checked = self.config.update_checked;
        let job = self.update.job.as_ref().map(|(j, _)| *j);
        let installed = self.update.installed.clone();
        let line = match (&job, &self.update.opened, &found) {
            _ if installed.is_some() => format!("Version {} is installed. Restart Graphelier to use it.", installed.as_deref().unwrap_or_default()),
            (Some(Job::Check { .. }), ..) => "Checking for a new version…".to_string(),
            (Some(Job::Install), ..) => "Downloading the update…".to_string(),
            (None, Some(v), _) => format!("The installer of version {v} is open. Follow its steps. Graphelier then restarts by itself."),
            (None, None, Some(v)) => format!("Version {v} is available."),
            (None, None, None) if checked == 0 => "Not checked yet.".to_string(),
            (None, None, None) => "You have the newest version.".to_string(),
        };
        kit::card(ui, |ui| {
            ui.label(RichText::new(line).size(12.5).color(pal().ink));
            if let Some(why) = installed.as_ref().and_then(|_| self.restart_waits_for()) {
                kit::hint(ui, why);
            }
            if checked > 0 && job.is_none() {
                kit::hint(ui, &format!("Last checked {}.", ago(checked, crate::history::unix_now())));
            }
            if let Some(e) = &self.update.error {
                ui.label(RichText::new(format!("Error: {e}.")).size(11.5).color(pal().danger));
            }
        });
        ui.add_space(6.0);
        ui.add_enabled_ui(job.is_none(), |ui| {
            ui.horizontal(|ui| {
                if installed.is_some() {
                    if kit::button(ui, "Restart now", true, false) {
                        self.restart(ui.ctx());
                    }
                } else if let Some(v) = &found {
                    if can_install() && kit::button(ui, &format!("Update to {v}…"), true, false) {
                        self.start_update_job(Job::Install);
                    }
                    if kit::button(ui, "Open the release page", !can_install(), false) {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(page(v)));
                    }
                }
                if kit::button(ui, "Check now", false, false) {
                    self.start_update_job(Job::Check { asked: true });
                }
            });
        });
        ui.add_space(4.0);
        if turned_off(crate::brand::shell("GRAPHLR_UPDATE_CHECK")) {
            kit::hint(ui, "The daily check is off: GRAPHLR_UPDATE_CHECK is 0.");
        } else if kit::check(ui, &mut self.config.update_auto, "Check for a new version once a day") {
            self.save_config(now);
        }
        kit::hint(ui, "A check asks GitHub for the newest release. It sends nothing about you or your workflows. Nothing is downloaded or installed until you click. After an update, Graphelier restarts with the same workflows open.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str, name: &str, url: &str, digest: &str) -> Value {
        json::parse(&format!(r#"{{"tag_name":"{tag}","assets":[{{"name":"{name}","size":5,"digest":"{digest}","browser_download_url":"{url}"}}]}}"#)).unwrap()
    }

    #[test]
    fn versions_are_ordered_as_numbers_and_a_beta_comes_before_its_release() {
        for (new, old) in [("0.1.1", "0.1.0"), ("0.10.0", "0.9.9"), ("1.0.0", "1.0.0-beta.2"), ("1.0.0-beta.10", "1.0.0-beta.9"), ("1.0.0-beta.1", "1.0.0-beta"), ("1.0.0-rc", "1.0.0-beta")] {
            assert!(newer(new, old) && !newer(old, new) && !newer(new, new), "{new} {old}");
        }
        for bad in ["", "1.2", "1.2.3.4", "1.2.x", "1.2.3-", "1.2.3/../x", "1.2.3-a b", "-1.2.3", "99999999999999999999.0.0"] {
            assert!(!valid(bad) && !newer(bad, "0.0.1"), "{bad}");
        }
        assert!(valid(APP_VERSION), "this build could never see an update");
    }

    #[test]
    fn a_release_gives_its_version_and_only_an_installer_from_this_repository() {
        let kinds = installers("macos", "aarch64");
        let (name, sha) = ("Graphelier-0.2.0-macos-arm64.pkg", "a".repeat(64));
        let url = format!("https://github.com/{REPO}/releases/download/v0.2.0/{name}");
        let digest = format!("sha256:{sha}");
        let good = read_release(&answer("v0.2.0", name, &url, &digest), kinds).unwrap();
        assert_eq!(good, Release { version: "0.2.0".into(), installer: Some(Asset { url: url.clone(), size: 5, sha256: sha }) });
        let other = url.replace(REPO, "someone/else");
        for (name, url, digest) in [(name, other.as_str(), digest.as_str()), (name, &url, ""), (name, &url, "sha256:123"), ("Graphelier-0.2.0-macos-x64.pkg", &url, &digest)] {
            assert_eq!(read_release(&answer("v0.2.0", name, url, digest), kinds).unwrap().installer, None, "{name} {url} {digest}");
        }
        assert!(installers("windows", "x86_64").is_empty() && installers("linux", "x86_64").is_empty());
        for bad in ["", "nightly", "v1", "v1.2.3;x"] {
            assert!(read_release(&answer(bad, name, &url, &digest), kinds).is_err(), "{bad}");
        }
        assert!(read_release(&Value::Null, kinds).is_err());
    }

    #[test]
    fn requests_use_https_only_and_ignore_a_curlrc() {
        let c = curl();
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args[0], "-q", "it only counts as the first option");
        assert!(args.windows(2).any(|w| w == ["--proto", "=https"]) && args.windows(2).any(|w| w == ["--proto-redir", "=https"]) && args.contains(&"--fail".to_string()));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_download_is_kept_only_when_its_size_and_checksum_match() {
        let dir = crate::safefs::test_dir().join(format!("update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (part, dest) = (dir.join("Graphelier-0.2.0.part"), dir.join("Graphelier-0.2.0.pkg"));
        // `printf hello | shasum -a 256`
        let right = Asset { url: String::new(), size: 5, sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824".into() };
        for (text, asset) in [("hellO", right.clone()), ("hello", Asset { size: 6, ..right.clone() }), ("hello", Asset { sha256: "0".repeat(64), ..right.clone() })] {
            std::fs::write(&part, text).unwrap();
            assert!(accept(&part, &asset, &dest).unwrap_err().contains("not the file"));
            assert!(!part.exists() && !dest.exists());
        }
        std::fs::write(&part, "hello").unwrap();
        accept(&part, &right, &dest).unwrap();
        assert!(dest.exists() && !part.exists());
        std::fs::write(dir.join("notes.txt"), "mine").unwrap();
        remove_old(&dir);
        assert!(!dest.exists() && dir.join("notes.txt").exists(), "only installers are removed");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The real thing, by hand: `cargo test live_release -- --ignored`. Asks GitHub and downloads the newest macOS archive.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "uses the network"]
    fn live_release_is_read_and_its_download_verified() {
        assert!(valid(&latest().unwrap().version));
        let mut c = curl();
        c.arg(format!("https://api.github.com/repos/{REPO}/releases/latest"));
        let v = json::parse(&String::from_utf8_lossy(&run(c, "ask").unwrap())).unwrap();
        let r = read_release(&v, &["macos-arm64.zip"]).unwrap();
        let (asset, dir) = (r.installer.unwrap(), crate::safefs::test_dir().join("live-update"));
        let file = download(&asset, &r.version, &dir).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().len(), asset.size);
        let wrong = Asset { url: asset.url.replace(".zip", ".nothing"), ..asset };
        assert!(download(&wrong, &r.version, &dir).unwrap_err().starts_with("couldn't download the update"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing is left of a failed download");
    }

    #[test]
    fn only_an_app_bundle_is_updated_in_place() {
        assert!(in_app_bundle(Path::new("/Applications/Graphelier.app/Contents/MacOS/graphlr")));
        for exe in ["/src/target/release/graphlr", "/usr/local/bin/graphlr", "/x/Contents/MacOS/graphlr", "graphlr", "/"] {
            assert!(!in_app_bundle(Path::new(exe)), "{exe}");
        }
    }

    #[test]
    fn a_finished_installer_restarts_an_app_with_nothing_to_lose() {
        let ctx = Context::default();
        let mut app = App::new();
        app.installed_for_test("999.0.0", &ctx);
        assert!(app.restarting() && app.update_installed() == Some("999.0.0"));
        // a run is not stopped without being asked
        let mut app = App::new();
        app.run.status = crate::runview::RunStatus::Running;
        app.installed_for_test("999.0.0", &ctx);
        assert!(!app.restarting() && app.restart_waits_for().is_some_and(|w| w.contains("run")));
        assert!(app.toast.as_ref().is_some_and(|(m, _, _)| m.contains("999.0.0 is installed")));
    }

    #[test]
    fn a_restart_opens_the_same_workflows_with_the_same_one_in_front() {
        let dir = crate::safefs::test_dir().join("reopen after update");
        std::fs::create_dir_all(&dir).unwrap();
        let files = ["one.py", "two.py", "three.py"].map(|n| dir.join(n));
        for f in &files {
            std::fs::write(f, include_str!("../fixtures/react_agent.py")).unwrap();
        }
        let mut app = App::new();
        files.iter().for_each(|f| app.import_file(f, 0.0));
        app.open_graph(crate::docs::blank_graph(), "Never saved".into(), false);
        app.switch_to(app.find_doc_by_path(&files[1]).unwrap());
        let mut args: Vec<OsString> = vec!["graphlr".into()];
        args.extend(app.reopen_list());
        std::fs::remove_file(&files[0]).unwrap(); // gone in the meantime: left out, without an error
        let (front, paths) = reopen_args(&args).unwrap();
        assert_eq!((front, paths.len()), (1, 3));
        let mut new = App::new();
        new.reopen(front, paths, 0.0);
        assert!(new.open_error.is_none() && new.find_doc_by_path(&files[2]).is_some());
        assert_eq!(new.find_doc_by_path(&files[1]), Some(new.active));

        let line = |a: &[&str]| a.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(reopen_args(&line(&["graphlr"])).is_none() && reopen_args(&line(&["graphlr", "a.py"])).is_none());
        assert_eq!(reopen_args(&line(&["graphlr", "--reopen"])), Some((0, &[][..])));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_app_counts_as_installed_only_with_its_version_and_a_valid_signature() {
        let app = crate::safefs::test_dir().join("installed/Graphelier.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        assert!(!is_installed(&app, "0.2.0"), "not there yet");
        // the lines as `build_production.sh` writes them
        let script = include_str!("../build_production.sh");
        let start = script.find("<?xml version=\"1.0\" encoding=\"UTF-8\"?>").unwrap();
        let plist = &script[start..start + script[start..].find("</plist>").unwrap() + 9];
        std::fs::write(app.join("Contents/Info.plist"), plist.replace("$VERSION", "0.2.0").replace("$BIN", "graphlr").replace("$BUNDLE_ID", "test.graphelier").replace("$APP_NAME", "Graphelier")).unwrap();
        std::fs::copy("/usr/bin/true", app.join("Contents/MacOS/graphlr")).unwrap();
        assert_eq!(bundle_version(&app).as_deref(), Some("0.2.0"));
        assert!(!is_installed(&app, "0.2.0"), "not signed: still being copied");
        assert!(Command::new("/usr/bin/codesign").args(["--force", "--deep", "--sign", "-"]).arg(&app).stderr(Stdio::null()).status().unwrap().success());
        assert!(is_installed(&app, "0.2.0") && !is_installed(&app, "0.3.0"));
        std::fs::remove_dir_all(app.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_daily_check_waits_a_day_and_survives_a_wrong_clock() {
        assert!(due(0, 1_800_000_000) && due(1_800_000_000, 1_800_000_000 + DAY) && due(1_900_000_000, 1_800_000_000));
        assert!(!due(1_800_000_000, 1_800_000_000 + DAY - 1));
        assert!(turned_off(Some("0".into())) && !turned_off(Some("1".into())) && !turned_off(None));
        assert_eq!([ago(100, 100), ago(100, 160), ago(100, 100 + 7200), ago(100, 100 + 3 * DAY)], ["just now", "1 minute ago", "2 hours ago", "3 days ago"]);
    }

    #[test]
    fn a_found_version_is_offered_until_this_program_has_it() {
        let mut app = App::new();
        assert_eq!(app.update_found(), None);
        app.update_job_done(Job::Check { asked: false }, Ok(Done::Latest("999.0.0".into())), 1.0);
        assert_eq!(app.update_found(), Some("999.0.0"));
        assert!(app.config.update_checked > 0);
        app.update_job_done(Job::Check { asked: false }, Err("no network".into()), 1.0);
        assert!(app.update.error.is_none() && app.update_found().is_some(), "a daily check fails silently");
        app.update_job_done(Job::Check { asked: true }, Err("no network".into()), 1.0);
        assert_eq!(app.update.error.as_deref(), Some("no network"));
        app.update_job_done(Job::Check { asked: true }, Ok(Done::Latest(APP_VERSION.into())), 1.0);
        assert_eq!(app.update_found(), None);
    }
}
