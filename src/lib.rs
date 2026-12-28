use anyhow::{ensure, Context, Result};
use serde::Deserialize;
#[derive(Deserialize, Debug)]
struct Engine {
    tag: String,
    version: String,
    protocol: u8,
    archive: String,
    cmd_sha: String,
    sha: String,
}
#[derive(Deserialize, Debug)]
struct Driver {
    version: String,
    protocol: u8,
    sha: String,
}
#[derive(Deserialize, Debug)]
struct Catalog {
    engines: Vec<Engine>,
    drivers: Vec<Driver>,
}
static RELEASES: std::sync::LazyLock<Catalog> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../releases.json"))
        .expect("invalid embedded release catalog")
});
fn pair(tag: &str, ver: &str) -> Result<(&'static Engine, &'static Driver)> {
    let e = RELEASES
        .engines
        .iter()
        .find(|e| e.tag == tag)
        .context("Unknown Kanata version")?;
    let d = RELEASES
        .drivers
        .iter()
        .find(|d| d.version == ver)
        .context("Unknown driver version")?;
    ensure!(e.protocol == d.protocol, "Incompatible driver protocol");
    Ok((e, d))
}
#[cfg(test)]
mod tests {
    #[test]
    fn paused_background_keeps_monitoring_without_reprobing_components() {
        use super::*;
        let mut m = Manager {
            initialized: true,
            ..Default::default()
        };
        m.p.paused = true;
        assert!(m.quiet_tick("tick", "background"));
        for (a, v) in [("tick", ""), ("tick", "onboarding"), ("wake", "background")] {
            assert!(!m.quiet_tick(a, v));
        }
        m.running = true;
        assert!(!m.quiet_tick("tick", "background"));
        m.running = false;
        m.wanted = true;
        assert!(!m.quiet_tick("tick", "background"));
        m.wanted = false;
        m.p.paused = false;
        assert!(!m.quiet_tick("tick", "background"));
    }

    #[test]
    fn compatibility() {
        assert!(super::pair("1.12.0", "9.0.0").is_err());
        assert!(super::pair("1.12.0", "6.2.0").is_ok());
    }
}
mod diagnostics;
mod driver_updates;
mod install;
mod staged;
mod updates;
mod watch;
mod writeback;
fn atomic(p: &std::path::Path, data: &[u8]) -> Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let tmp = p.with_extension(format!("pending-{}", std::process::id()));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = (|| {
        f.write_all(data)?;
        f.sync_all()?;
        std::fs::rename(&tmp, p)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    Ok(result?)
}

use install::{BIN, PKG};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Prefs {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    cmd_allowed: bool,
    engine: String,
    driver: String,
    config: String,
    interval: u64,
    update_checks: bool,
    watch: bool,
    reload: bool,
    auto_start: bool,
    paused: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    lost_grant: String,
    overrides: BTreeMap<String, bool>,
}
fn recommended() -> &'static Engine {
    RELEASES
        .engines
        .iter()
        .find(|e| !e.tag.contains('-'))
        .expect("stable release")
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            cmd_allowed: false,
            engine: recommended().tag.clone(),
            driver: RELEASES
                .drivers
                .iter()
                .find(|d| d.protocol == recommended().protocol)
                .expect("stable driver")
                .version
                .clone(),
            config: String::new(),
            interval: 5,
            update_checks: true,
            watch: true,
            reload: false,
            auto_start: false,
            paused: false,
            lost_grant: String::new(),
            overrides: BTreeMap::new(),
        }
    }
}
impl Prefs {
    fn should_start(&self) -> bool {
        self.auto_start && !self.paused && self.lost_grant.is_empty() && !self.config.is_empty()
    }
}
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct PrivacyCheck {
    component: String,
    at: u64,
    bits: i32,
    dates: [u64; 2],
    #[serde(default, skip_serializing)]
    manual: bool, // Ignore manual confirmations from v0.3.7.
}
#[derive(Serialize)]
struct ComponentChange {
    #[serde(skip)]
    driver_update: bool,
    engine: String,
    driver: String,
    variant: &'static str,
    setup: bool,
    token: String,
}
#[derive(Default)]
struct Manager {
    updates: updates::Check,
    driver_updates: driver_updates::Check,
    pending_change: Option<ComponentChange>,
    history_check: PrivacyCheck,
    driver_install: String,
    p: Prefs,
    dir: PathBuf,
    running: bool,
    wanted: bool,
    helper: bool,
    ext: bool,
    vhid: bool,
    installed_engine: String,
    installed_cmd: bool,
    installed_driver: String,
    permissions: i32,
    live_privacy: i32,
    access_action: &'static str,
    valid: Option<bool>,
    error: String,
    notice: String,
    devices: Vec<Value>,
    native: Vec<profile::NativeDevice>,
    list_engine: String,
    list_error: String,
    save_token: String,
    monitor: watch::Monitor,
    last: Option<Instant>,
    last_health: Option<Instant>,
    hid_cache: Option<(Instant, std::collections::BTreeSet<String>)>,
    fingerprint: String,
    identity: Option<(u64, i64)>,
    initialized: bool,
    history: std::collections::VecDeque<String>,
    report: String,
    staged: Option<staged::Candidate>,
}
fn request(mut socket: UnixStream, verb: u8) -> Result<bool> {
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(1)))?;
    socket.write_all(&[verb])?;
    let mut result = [0];
    socket.read_exact(&mut result)?;
    match result[0]{b'0'=>Ok(false),b'1'=>Ok(true),_=>anyhow::bail!("Service did not reach the requested state. Check the driver, privacy grants and selected keyboards.")}
}
fn control(verb: u8) -> Result<bool> {
    let sock = UnixStream::connect("/Library/KanataGUI/control.sock")
        .context("Control helper unavailable. Check installation and the current account.")?;
    request(sock, verb)
}
fn output(tool: &str, args: &[&str]) -> Result<String> {
    let o = Command::new(tool).args(args).output()?;
    ensure!(o.status.success(), "{tool} failed ({})", o.status);
    Ok(String::from_utf8(o.stdout)?)
}
fn editor_flags(path: &Path) -> &'static [&'static str] {
    // Never dispatch a script or another arbitrary file type as an application.
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("kbd"))
    {
        &["", "-t", "-e"]
    } else {
        &["-t", "-e"]
    }
}
fn open_config(path: &str) -> Result<()> {
    ensure!(
        Path::new(path).is_absolute() && Path::new(path).is_file(),
        "The selected file is missing. Choose a configuration in General."
    );
    for &flag in editor_flags(Path::new(path)) {
        if Command::new("/usr/bin/open")
            .args([flag].into_iter().filter(|f| !f.is_empty()))
            .arg(path)
            .output()?
            .status
            .success()
        {
            return Ok(());
        }
    }
    reveal(path, true)?;
    anyhow::bail!("No text editor could open the configuration. It was revealed in Finder.")
}
fn reveal(path: &str, show: bool) -> Result<()> {
    let mut c = Command::new("/usr/bin/open");
    if show {
        c.arg("-R");
    }
    ensure!(
        !path.is_empty() && c.arg(path).status()?.success(),
        "Unable to open selection"
    );
    Ok(())
}
fn check(bin: &Path, path: &Path) -> Result<()> {
    let o = Command::new(bin)
        .arg("--cfg")
        .arg(path)
        .arg("--check")
        .output()?;
    ensure!(
        o.status.success(),
        "Kanata rejected {}. {}",
        path.display(),
        String::from_utf8_lossy(&o.stderr)
            .lines()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(300)
            .collect::<String>()
    );
    Ok(())
}
fn identify(hash: &str) -> Option<(&'static str, bool)> {
    RELEASES
        .engines
        .iter()
        .find(|e| e.sha == hash || e.cmd_sha == hash)
        .map(|e| (e.tag.as_str(), e.cmd_sha == hash))
}
fn installed() -> Option<(&'static str, bool)> {
    identify(&install::sha(Path::new(BIN)).ok()?)
}
fn variant(cmd: bool) -> &'static str {
    if cmd {
        "cmd_allowed"
    } else {
        "Standard"
    }
}
fn privacy(action: &str) -> i32 {
    #[cfg(not(test))]
    {
        extern "C" {
            fn kg_privacy_status() -> i32;
            fn kg_show_privacy(which: i32);
        }
        // SAFETY: linked native shell exposes these two no-ownership C functions.
        unsafe {
            match action {
                "input" => kg_show_privacy(1),
                "access" => kg_show_privacy(2),
                _ => {}
            }
            kg_privacy_status()
        }
    }
    #[cfg(test)]
    {
        let _ = action;
        0
    }
}
fn bit(v: i32) -> &'static str {
    match v & 3 {
        1 => "on",
        2 => "off",
        3 => "stale",
        _ => "unknown",
    }
}
fn start_notice(restarted: bool) -> &'static str {
    if restarted {
        "Kanata restarted successfully with the new settings."
    } else {
        "Kanata is running."
    }
}
impl Manager {
    fn load(dir: PathBuf) -> Result<Self> {
        let path = dir.join("settings.json");
        let mut p: Prefs = if path.try_exists()? {
            serde_json::from_slice(&fs::read(path)?)?
        } else {
            Prefs::default()
        };
        pair(&p.engine, &p.driver)?;
        ensure!((1..=60).contains(&p.interval), "Invalid stored interval");
        p.interval = p.interval.max(5);
        let history_check = fs::read(dir.join("privacy.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<PrivacyCheck>(&b).ok())
            .filter(|c| !c.manual)
            .unwrap_or_default();
        Ok(Self {
            history_check,
            dir,
            p,
            ..Self::default()
        })
    }
    fn ensure_dir(&self) -> Result<()> {
        if !self.dir.try_exists()? {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&self.dir)?
        }
        ensure!(
            fs::symlink_metadata(&self.dir)?.is_dir(),
            "Unexpected preferences path"
        );
        Ok(())
    }
    fn save(&self) -> Result<()> {
        self.ensure_dir()?;
        atomic(
            &self.dir.join("settings.json"),
            &serde_json::to_vec_pretty(&self.p)?,
        )
    }
    fn choose(&mut self, tag: &str) -> Result<()> {
        let e = RELEASES
            .engines
            .iter()
            .find(|e| e.tag == tag)
            .context("Unknown version")?;
        if pair(tag, &self.p.driver).is_err() {
            self.p.driver = RELEASES
                .drivers
                .iter()
                .find(|d| d.protocol == e.protocol)
                .context("Missing driver")?
                .version
                .clone();
            self.notice = format!(
                "Matched Kanata {tag} with driver {}. Nothing installed yet.",
                self.p.driver
            );
        }
        self.p.engine = tag.to_string();
        Ok(())
    }
    fn choose_driver(&mut self, version: &str) -> Result<()> {
        if pair(&self.p.engine, version).is_err() {
            self.p.engine = RELEASES
                .engines
                .iter()
                .filter(|e| pair(&e.tag, version).is_ok())
                .min_by_key(|e| e.tag.contains('-'))
                .context("No compatible Kanata release for this driver")?
                .tag
                .clone();
            self.notice = format!(
                "Matched driver {version} with Kanata {}. Nothing installed yet.",
                self.p.engine
            );
        }
        self.p.driver = version.to_owned();
        Ok(())
    }
    fn select_variant(&mut self, v: &str) -> Result<()> {
        self.p.cmd_allowed = match v {
            "Standard" => false,
            "cmd_allowed" => true,
            _ => anyhow::bail!("Unknown engine variant"),
        };
        Ok(())
    }
    fn change_token(&self, engine: &str, driver: &str, kind: &str) -> String {
        format!(
            "{}:{}:{}:{}:{}:{}:{engine}:{driver}:{kind}",
            self.component(),
            self.helper,
            self.running,
            self.p.engine,
            self.p.driver,
            self.p.cmd_allowed
        )
    }
    fn plan_change(&mut self, action: &str, value: &str) -> Result<()> {
        self.pending_change = None;
        let mut draft = Self {
            p: self.p.clone(),
            dir: self.dir.clone(),
            ..Self::default()
        };
        let mut imported = false;
        match action {
            "engine" => draft.choose(value)?,
            "driver" => draft.choose_driver(value)?,
            "planDriverUpdate" => {
                self.require_driver_offer(value)?;
                draft.p.driver = value.to_owned();
            }
            "variant" => draft.select_variant(value)?,
            "localDriver" | "localEngine" => {
                imported = draft.load_component(Path::new(value), action == "localDriver")?;
            }
            _ => anyhow::bail!("Unknown component"),
        }
        let p = draft.p;
        let setup = !self.helper || !self.matches_prefs(&p);
        if !(imported && setup)
            && p.engine == self.p.engine
            && p.driver == self.p.driver
            && p.cmd_allowed == self.p.cmd_allowed
        {
            self.notice = draft.notice;
            return Ok(());
        }
        let kind = variant(p.cmd_allowed);
        self.pending_change = Some(ComponentChange {
            driver_update: action == "planDriverUpdate",
            token: self.change_token(&p.engine, &p.driver, kind),
            setup,
            engine: p.engine,
            driver: p.driver,
            variant: kind,
        });
        Ok(())
    }
    fn pause_for_setup(&mut self) -> Result<()> {
        if self.helper {
            self.running =
                control(b'p').context("Could not pause Kanata. No components changed.")?;
            ensure!(
                !self.running,
                "Kanata is still running. No components changed."
            );
        } else if self.running || self.identity.is_some() {
            let status = output("/bin/launchctl", &["print", "system/dev.kanata-gui.engine"]);
            ensure!(status.is_ok_and(|text| text.lines().any(|l| l.trim() == "state = not running")),
                "Cannot confirm Kanata is stopped. Check the control helper before changing components.");
        }
        self.wanted = false;
        self.p.paused = true;
        self.save()
    }
    fn apply_components(&mut self, token: &str) -> Result<()> {
        let c = self
            .pending_change
            .take()
            .context("Select the components again.")?;
        ensure!(
            token == c.token && token == self.change_token(&c.engine, &c.driver, c.variant),
            "Kanata’s state changed. Review the selection again."
        );
        pair(&c.engine, &c.driver)?;
        if c.driver_update {
            self.require_driver_offer(&c.driver)?;
        }
        self.pause_for_setup()?;
        let old = self.p.clone();
        self.p.engine = c.engine;
        self.p.driver = c.driver;
        self.p.cmd_allowed = c.variant == "cmd_allowed";
        if let Err(e) = self.save() {
            self.p = old;
            return Err(e);
        }
        self.notice = if !c.setup {
            "Selected the installed components. Choose Resume when ready."
        } else if self.p.cmd_allowed && self.p.config.is_empty() {
            "Select a config, then choose Review & Install in Kanata Components."
        } else {
            "Remapping is paused. Setup is pending."
        }
        .into();
        Ok(())
    }
    fn matches(&self) -> bool {
        self.matches_prefs(&self.p)
    }
    fn matches_prefs(&self, p: &Prefs) -> bool {
        self.installed_cmd == p.cmd_allowed
            && self.installed_engine == p.engine
            && self.installed_driver == p.driver
    }
    fn component(&self) -> String {
        format!(
            "{}:{}:{}:{}:{:?}",
            self.installed_engine,
            self.installed_cmd,
            self.installed_driver,
            self.driver_install,
            self.identity
        )
    }
    fn remember(&mut self, scan: bool) {
        let live = self.live_privacy;
        if self.installed_engine.is_empty() || live & 128 == 0 || live & 48 == 0 {
            return;
        }
        let component = self.component();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let c = &mut self.history_check;
        if c.component != component {
            *c = PrivacyCheck {
                component,
                ..Default::default()
            };
        }
        for (idx, seen, mask) in [(0, 16, 3), (1, 32, 12)] {
            if live & seen == 0 {
                continue;
            }
            if scan || c.bits & mask != live & mask || c.dates[idx] == 0 {
                c.at = now;
                c.dates[idx] = now;
                c.bits = (c.bits & !mask) | (live & mask);
            }
        }
    }
    fn save_history(&self) -> Result<()> {
        self.ensure_dir()?;
        atomic(
            &self.dir.join("privacy.json"),
            &serde_json::to_vec(&self.history_check)?,
        )
    }
    fn state(&self) -> Value {
        let p = &self.p;
        let c = &self.history_check;
        let current = self.matches() && self.identity.is_some() && c.component == self.component();
        let mut state = json!({"kanataUpdate":self.update_state(),
        "lastCheck":c,"checkCurrent":current,"privacyReady":current && self.live_privacy & (128|48|15) == (128|48|5),
        "running":self.running,"installed":self.matches(),"helper":self.helper,"extension":self.ext,"driverHelper":self.vhid,
   "kanataStage":self.staged.as_ref().filter(|s| s.variant == variant(p.cmd_allowed)),
   "accessAction":self.access_action,"lostGrant":p.lost_grant,"livePrivacy":self.live_privacy,"managerStale":self.permissions & 64 != 0,
   "input":bit(self.permissions),"access":bit(self.permissions>>2),"config":p.config,"valid":match self.valid{Some(true)=>"yes",Some(false)=>"no",None=>"unknown"},
   "logs":self.history.iter().rev().collect::<Vec<_>>(),"report":self.report,"capture":diagnostics::capture(),"error":self.error,"notice":self.notice,"engine":p.engine,"driver":p.driver,"variant":variant(p.cmd_allowed),"installedVariant":variant(self.installed_cmd),"installedEngine":self.installed_engine,"installedDriver":self.installed_driver,
   "recommended":recommended().tag,"engines":RELEASES.engines.iter().take(5).map(|e|&e.tag).collect::<Vec<_>>(),"drivers":RELEASES.drivers.iter().take(5).map(|d|&d.version).collect::<Vec<_>>(),
   "interval":p.interval,"watch":p.watch,"reload":p.reload,"autoStart":p.auto_start,"devices":self.devices,"selected":!p.config.is_empty(),"native":self.native,"listError":self.list_error,"saveToken":if self.valid==Some(true){self.save_token.as_str()}else{""}});
        state["driverUpdate"] = self.driver_update_state();
        state
    }
    fn quiet_tick(&self, action: &str, value: &str) -> bool {
        action == "tick" && value == "background" && self.p.paused && !self.running && !self.wanted
    }
    fn status(&mut self, force: bool) {
        self.poll_status(force, false);
    }
    fn poll_status(&mut self, force: bool, quiet: bool) {
        let current = control(b'?');
        self.helper = current.is_ok();
        self.running = current.unwrap_or(false);
        let seconds = if quiet && !self.running { 60 } else { 12 };
        if force
            || self
                .last_health
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(seconds))
        {
            self.last_health = Some(Instant::now());
            let id = fs::metadata(BIN).ok().map(|m| (m.ino(), m.ctime()));
            if id != self.identity {
                self.permissions = 0;
                self.live_privacy = 0;
                self.valid = None;
                self.identity = id;
            }
            (self.installed_engine, self.installed_cmd) = installed()
                .map(|(tag, cmd)| (tag.to_owned(), cmd))
                .unwrap_or_default();
            let info = output("/usr/sbin/pkgutil", &["--pkg-info", PKG]).unwrap_or_default();
            self.driver_install = info
                .lines()
                .find_map(|l| l.strip_prefix("install-time: "))
                .unwrap_or_default()
                .to_owned();
            self.installed_driver = info
                .lines()
                .find_map(|l| l.strip_prefix("version: "))
                .unwrap_or_default()
                .into();
            self.ext = output("/usr/bin/systemextensionsctl", &["list"]).is_ok_and(|s| {
                s.lines().any(|l| {
                    l.contains("G43BCU2T37") && l.contains(PKG) && l.contains("[activated enabled]")
                })
            });
            self.vhid = output("/bin/launchctl", &["print", "system/dev.kanata-gui.vhid"])
                .is_ok_and(|s| {
                    s.lines().find_map(|l| l.trim().strip_prefix("state = ")) == Some("running")
                });
        }
    }
    fn observe(&mut self, bits: i32) {
        self.live_privacy = bits;
        // Only replace cached rows for the pane actually seen (Privacy.swift).
        for (seen, mask) in [(16, 3), (32, 12 | 64)] {
            if bits & seen != 0 {
                self.permissions = (self.permissions & !mask) | (bits & mask)
            }
        }
    }
    fn verify(&mut self, apply: bool) -> Result<()> {
        ensure!(
            !self.p.config.is_empty(),
            "Choose a Kanata configuration first."
        );
        ensure!(
            installed().is_some(),
            "Install Kanata before validating a configuration."
        );
        let result = if apply && self.installed_cmd {
            let receipt = fs::read_to_string(install::RECEIPT)
                .context("Set up cmd_allowed again to approve this profile.")?;
            install::approved(&self.p, &receipt).map(|_| ())
        } else {
            stage(Path::new(BIN), &self.dir, &self.p, apply)
        };
        self.valid = Some(result.is_ok());
        result
    }
    fn start(&mut self, restart: bool) -> Result<()> {
        ensure!(
            self.helper && self.ext && self.vhid,
            "Finish installation and enable the driver first."
        );
        pair(&self.installed_engine, &self.installed_driver)?;
        self.verify(true)?;
        self.running =
            control(if restart { b'r' } else { b's' }).map_err(|e| self.startup_error(e))?;
        std::thread::sleep(Duration::from_millis(500));
        self.running = control(b'?')?;
        if !self.running {
            return Err(self.startup_error(anyhow::anyhow!("Worker exited during startup")));
        }
        self.error.clear();
        self.access_action = "";
        self.wanted = true;
        self.p.paused = false;
        self.p.lost_grant.clear();
        self.notice = start_notice(restart).into();
        Ok(())
    }
    fn scan(&mut self, wake: bool, force: bool) -> Result<()> {
        self.poll_scan(wake, force, false)
    }
    fn poll_scan(&mut self, wake: bool, force: bool, quiet: bool) -> Result<()> {
        let first = self.last.is_none();
        if !force
            && !wake
            && !first
            && self
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_secs(self.p.interval))
        {
            return Ok(());
        }
        self.last = Some(Instant::now());
        // Without a controller or engine there's no hotplug restart to service.
        // Keep checking config and includes at the user's interval regardless.
        let cached = self.hid_cache.as_ref().filter(|(at, _)| {
            quiet
                && !self.helper
                && self.installed_engine.is_empty()
                && !first
                && !wake
                && !force
                && at.elapsed() < Duration::from_secs(60)
        });
        let (topology, mut names) = if let Some((_, names)) = cached {
            (false, names.clone())
        } else {
            let (ids, names) = watch::hid(&output(
                "/usr/bin/hidutil",
                &["list", "--ndjson", "--matching", "keyboard"],
            )?)?;
            self.hid_cache = Some((Instant::now(), names.clone()));
            (self.monitor.changed(ids, true, wake), names)
        };
        let changed = topology && self.p.watch && (self.running || self.wanted);
        if self.installed_engine.is_empty() {
            self.native.clear();
            self.list_error.clear();
        } else if force || topology || first || self.list_engine != self.installed_engine {
            self.list_engine = self.installed_engine.clone();
            match output(BIN, &["--list"]) {
                Ok(raw) => {
                    self.native = profile::table(&raw);
                    self.list_error.clear();
                    if self.native.is_empty() && !raw.contains("Available keyboard devices") {
                        self.list_error =
                            "Unrecognized Kanata device output. Showing macOS discovery only."
                                .into();
                    }
                }
                Err(e) => {
                    self.native.clear();
                    self.list_error = format!("Kanata --list: {e}. Showing macOS discovery only.")
                }
            }
        }
        if !self.native.is_empty() {
            names = profile::physical_names(&self.native).into_iter().collect();
        }
        let mut config_changed = false;
        let src = if self.p.config.is_empty() {
            String::new()
        } else {
            let path = Path::new(&self.p.config);
            let s = fs::read_to_string(path)
                .inspect_err(|_| {
                    self.save_token.clear();
                    self.valid = None;
                    self.devices.clear();
                })
                .context("Cannot read selected configuration")?;
            use sha2::{Digest, Sha256};
            let mut h = Sha256::new();
            h.update(s.as_bytes());
            if let Ok(r) = watch::resolve(&s, path) {
                for p in r.files {
                    if let Ok(m) = fs::metadata(p) {
                        h.update(m.ino().to_le_bytes());
                        h.update(m.mtime().to_le_bytes());
                        h.update(m.mtime_nsec().to_le_bytes());
                    }
                }
            }
            let hash = format!("{:x}", h.finalize());
            config_changed = !self.fingerprint.is_empty() && hash != self.fingerprint;
            self.fingerprint = hash;
            s
        };
        self.devices = rows(&src, &self.p.overrides, &names, &self.native);
        self.save_token = writeback::token(&self.p, &src);
        if config_changed {
            self.valid = None;
        }
        if config_changed && self.installed_cmd {
            self.notice =
                "Config changed. Pause and approve the new cmd_allowed profile in Kanata Components."
                    .into();
        }
        let restart = !self.p.paused
            && (changed
                || (config_changed && self.p.reload && self.running && !self.installed_cmd));
        if !self.p.config.is_empty()
            && !self.installed_engine.is_empty()
            && self.valid.is_none()
            && !restart
        {
            let validation = if self.p.overrides.is_empty() {
                check(Path::new(BIN), Path::new(&self.p.config))
            } else {
                stage(Path::new(BIN), &self.dir, &self.p, false)
            };
            self.valid = Some(validation.is_ok());
            if let Err(err) = validation {
                self.record(&format!("Configuration check failed: {err}"));
            }
        }

        if restart {
            let was_running = self.running;
            self.start(was_running)?;
            if changed && was_running && !config_changed {
                self.notice = "Kanata restarted successfully after a keyboard change.".into();
            }
        }
        Ok(())
    }
    fn detect(&mut self, home: &Path, xdg: Option<&Path>) {
        if !self.p.config.is_empty() {
            return;
        }
        let base = xdg
            .filter(|p| p.is_absolute())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".config"));
        for file in [
            base.join("kanata/kanata.kbd"),
            home.join(".config/kanata/kanata.kbd"),
            home.join("Library/Application Support/kanata/kanata.kbd"),
            home.join("kanata.kbd"),
        ] {
            if file.is_file() && !file.starts_with(&self.dir) {
                if let Some(name) = file.to_str() {
                    self.p.config = name.to_owned();
                    self.p.paused = true;
                    self.p.overrides.clear();
                    self.record("Found default Kanata configuration. Choose another file in General if needed.");
                    break;
                }
            }
        }
    }
    fn passive(a: &str, v: &str) -> bool {
        matches!(a, "tick" | "logs" | "onboarding") || (a == "refresh" && v == "tab")
    }
    fn dispatch(&mut self, a: &str, v: &str) -> Result<()> {
        let first = !self.initialized;
        let before = (
            self.running,
            self.helper,
            self.ext,
            self.vhid,
            self.permissions,
            self.devices.len(),
        );
        let previous = self.error.clone();
        let passive = Self::passive(a, v);
        if !passive && a != "noop" {
            self.record(&format!("Action: {a}"));
        }
        let previous_check = self.history_check.clone();
        let result = self.act(a, v);
        if previous_check != self.history_check
            && a != "offboard"
            && !self.dir.as_os_str().is_empty()
        {
            if let Err(error) = self.save_history() {
                self.record(&format!("Could not save privacy check: {error}"));
                if result.is_ok() {
                    return Err(error);
                }
            }
        }
        let after = (
            self.running,
            self.helper,
            self.ext,
            self.vhid,
            self.permissions,
            self.devices.len(),
        );
        if first || before != after {
            self.record(&format!("Engine {} · control {} · driver {} · extension {} · Input Monitoring {} · Accessibility {} · device rows {}",if self.running{"running"}else{"stopped"},self.helper,self.vhid,self.ext,bit(self.permissions),bit(self.permissions>>2),self.devices.len()));
        }
        if let Err(e) = &result {
            let msg = format!("{e:#}");
            if msg != previous || a != "tick" {
                self.record(&format!("Error: {msg}"))
            }
        } else if !self.error.is_empty() && self.error != previous {
            self.record(&format!("Error: {}", self.error))
        } else if !self.notice.is_empty() && !passive {
            self.record(&self.notice.clone())
        }
        result
    }
    fn pause_if_disabled(&mut self, live: i32) -> Result<bool> {
        if !self.running || live & 128 == 0 || live & (256 | 512) == 0 {
            return Ok(false);
        }
        self.safety_pause(if live & 256 != 0 { "input" } else { "access" })?;
        Ok(true)
    }
    fn safety_pause(&mut self, grant: &str) -> Result<()> {
        let label = match grant {
            "input" => "Input Monitoring",
            "access" => "Accessibility",
            _ => anyhow::bail!("Unknown permission"),
        };
        self.wanted = false;
        self.p.paused = true;
        self.p.lost_grant = grant.into();
        self.permissions &= if grant == "input" { !3 } else { !12 };
        self.live_privacy = 0;
        // Release devices before any slow status/driver probes or disk I/O.
        let stopped = control(b'p');
        let saved = self.save();
        self.running = stopped
            .context("Permission lost. Could not confirm Kanata stopped. Pause it manually.")?;
        ensure!(!self.running, "Permission lost. Pause Kanata manually.");
        saved.context("Kanata stopped but could not save the pause.")?;
        self.notice = format!("Kanata paused because {label} was disabled or removed. Restore both permissions, then choose Resume.");
        Ok(())
    }
    fn force_health(&self, first: bool, a: &str, v: &str) -> bool {
        // Only reuse component probes across rapid navigation. Controller,
        // device listing and diagnostics still run, even on a cache hit.
        let fresh_tab = v == "tab"
            && matches!(a, "refresh" | "logs")
            && self
                .last_health
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        first || !(fresh_tab || matches!(a, "tick" | "noop"))
    }
    fn act(&mut self, a: &str, v: &str) -> Result<()> {
        let first = !self.initialized;
        self.initialized = true;
        if !Self::passive(a, v) && !matches!(a, "checkKanataUpdate" | "checkDriverUpdate") {
            self.error.clear();
            self.access_action = "";
            self.notice.clear()
        }
        if a == "updateChecks" {
            let previous = self.p.update_checks;
            self.p.update_checks = v.parse()?;
            if let Err(error) = self.save() {
                self.p.update_checks = previous;
                return Err(error);
            }
            if !self.p.update_checks {
                self.updates = updates::Check::default();
            }
            return Ok(());
        }
        if a == "testKanata" {
            return self.test_kanata(v);
        }
        if a == "downloadKanata" {
            return self.download_kanata(
                v,
                (std::env::consts::OS, std::env::consts::ARCH),
                install::download,
            );
        }
        if a == "permissionLoss" {
            return self.safety_pause(v);
        }
        if a == "stopForQuit" {
            // Unlike Pause, a normal shutdown must not suppress the next auto start.
            self.running = control(b'p')?;
            ensure!(!self.running, "Kanata is still running.");
            self.wanted = false;
            return Ok(());
        }
        let quiet = !first && self.quiet_tick(a, v);
        self.poll_status(self.force_health(first, a, v), quiet);
        self.poll_updates(a, updates::fetch);
        self.poll_driver(a == "checkDriverUpdate", driver_updates::fetch);
        if first {
            self.wanted = self.running;
        }
        match a {
            "checkKanataUpdate" | "checkDriverUpdate" => return Ok(()),
            "tick" | "refresh" | "wake" | "noop" | "onboarding" => {
                let viewing = a == "onboarding" || (a == "tick" && v == "onboarding");
                if viewing || (self.running && a == "tick" && v == "settingsActive") {
                    let live = if self.installed_engine.is_empty() {
                        privacy("status") & (128 | 64)
                    } else {
                        privacy(a)
                    };
                    if live & 128 == 0 {
                        self.permissions = 0;
                    }
                    self.observe(live);
                    self.remember(a == "onboarding");
                    if self.pause_if_disabled(live)? {
                        return Ok(());
                    }
                }
                if viewing || self.p.watch || self.p.reload || first || a != "tick" {
                    self.poll_scan(
                        a == "wake",
                        matches!(a, "refresh" | "onboarding"),
                        quiet && !self.running,
                    )?
                }
                if first && a == "tick" && self.p.should_start() && !self.running {
                    self.start(false)?;
                }
                if self.wanted && !self.running && self.helper && self.error.is_empty() {
                    self.error =
                        "Kanata stopped unexpectedly. Check permissions and connected devices."
                            .into()
                }
                return Ok(());
            }
            "logs" => {
                self.report();
                return Ok(());
            }
            "capture" => {
                ensure!(
                    !self.running && self.helper && installed().is_some(),
                    "Pause the managed engine first."
                );
                install::capture(&self.dir)?;
                ensure!(diagnostics::capture(), "Could not verify error capture.");
                self.report();
                self.notice = "Native engine errors enabled. Choose Resume when ready.".into();
            }
            "engine" | "driver" | "variant" | "localEngine" | "localDriver"
            | "planDriverUpdate" => return self.plan_change(a, v),
            "applyComponents" => return self.apply_components(v),
            "installKanata" => return self.install_kanata(v),
            "review" | "reviewKanata" => {
                ensure!(
                    self.p.cmd_allowed && !self.running,
                    "Pause Kanata before reviewing a command profile."
                );
                return Ok(());
            }
            "interval" => {
                let i = v.parse()?;
                ensure!(
                    (5..=60).contains(&i),
                    "Choose an interval from 5 to 60 seconds."
                );
                self.p.interval = i
            }
            "watch" => self.p.watch = v.parse()?,
            "reload" => self.p.reload = v.parse()?,
            "autoStart" => {
                self.p.auto_start = v.parse()?;
                if self.p.auto_start && self.p.lost_grant.is_empty() {
                    self.p.paused = false
                }
            }
            "select" => {
                let path = Path::new(v);
                ensure!(
                    path.is_absolute() && path.is_file() && !path.starts_with(&self.dir),
                    "Select a file outside the manager folder"
                );
                ensure!(
                    !self.running,
                    "Pause before choosing a different configuration."
                );
                if self.p.config != v {
                    self.ensure_dir()?;
                    ensure!(
                        !path.canonicalize()?.starts_with(self.dir.canonicalize()?),
                        "Select a file outside the manager folder"
                    );
                    fs::read_to_string(path).context("Cannot read selected configuration")?;
                    let prior = self.p.clone();
                    self.p.overrides.clear();
                    self.p.config = v.into();
                    self.p.paused = true;
                    if let Err(err) = self.save() {
                        self.p = prior;
                        return Err(err);
                    }
                    self.valid = None;
                    self.devices.clear();
                    self.fingerprint.clear();
                    self.save_token.clear();
                    self.wanted = false;
                }
                return self.scan(false, true);
            }
            "check" => {
                self.verify(false)?;
                self.notice = "Native Kanata validation passed.".into()
            }
            "pause" => {
                self.wanted = false;
                self.p.paused = true;
                self.running = control(b'p')?;
                self.save()?;
                ensure!(!self.running, "Unable to pause");
                self.notice = "Paused. Keyboards released.".into()
            }
            "resume" | "restart" => self.start(a == "restart" || self.running)?,
            "saveExclusions" => {
                ensure!(
                    installed().is_some() && v == self.save_token && !v.is_empty(),
                    "Refresh and review your device choices before saving."
                );
                check(Path::new(BIN), Path::new(&self.p.config))?;
                let backup = writeback::commit(&self.p, v, |path| check(Path::new(BIN), path))?;
                self.p.overrides.clear();
                self.save_token.clear();
                self.fingerprint.clear();
                self.valid = Some(true);
                self.save()?;
                self.scan(false, true)?;
                self.notice = format!("Saved macOS exclusions. Original: {}", backup.display());
            }
            "device" | "resetDevices" => {
                ensure!(!self.p.config.is_empty(), "Select a configuration first.");
                let old = self.p.overrides.clone();
                if a == "device" {
                    let entry = self
                        .devices
                        .iter()
                        .find(|o| o["name"] == v)
                        .context("Unknown keyboard")?;
                    ensure!(
                        entry["known"] == true && entry["hashLocked"] == false,
                        "Device selection must be managed in your configuration."
                    );
                    let desired = !entry["enabled"]
                        .as_bool()
                        .context("Unable to determine selection")?;
                    if profile::enabled(&fs::read_to_string(&self.p.config)?, v)? == desired {
                        self.p.overrides.remove(v);
                    } else {
                        self.p.overrides.insert(v.into(), desired);
                    }
                } else {
                    self.p.overrides.clear()
                }
                if let Err(e) = self.verify(false) {
                    self.p.overrides = old;
                    return Err(e);
                }
                self.save()?;
                self.scan(false, true)?;
                if self.installed_cmd {
                    self.notice =
                        "Pause and approve your new device selection in Kanata Components.".into();
                } else if self.running && !self.p.paused {
                    self.start(true)?;
                }
            }
            "showFile" => reveal(BIN, true)?,
            "revealConfig" => reveal(&self.p.config, true)?,
            "openConfig" => open_config(&self.p.config)?,
            "extensions" => reveal(
                "x-apple.systempreferences:com.apple.LoginItems-Settings.extension?ExtensionItems",
                false,
            )?,
            "input" | "access" => {
                ensure!(installed().is_some(), "Install the verified engine first.");
                ensure!(
                    self.helper && !self.running,
                    "Pause Kanata before editing its privacy permissions."
                );
                self.notice =
                    "Drag the kanata icon into the privacy list, then enable its switch.".into();
                if a == "access" {
                    self.save()?;
                    match diagnostics::register(&self.dir){ Ok(())=>self.record("Kanata completed its Accessibility request. Confirm the switch in System Settings."),Err(e)=>self.record(&format!("Accessibility: {e} Drag the engine icon into Settings manually.")) }
                    self.notice =
                        "Enable /Library/KanataGUI/kanata in Accessibility, not just Kanata GUI."
                            .into();
                }
                self.observe(privacy(a));
            }
            "install" => {
                ensure!(
                    !self.p.cmd_allowed || (!self.running && !v.is_empty()),
                    "Pause and review this command profile before installation."
                );
                self.pause_for_setup()?;
                let result = install::install(&self.dir, &self.p, v);
                self.status(true);
                result.context("Setup did not finish. Check Kanata Components before resuming.")?;
                ensure!(
                    self.matches(),
                    "Installation incomplete. Check package and engine versions."
                );
                self.notice =
                    "Installed. Approve the driver and privacy settings, then start Kanata.".into();
                if !self.ext {
                    reveal("x-apple.systempreferences:com.apple.LoginItems-Settings.extension?ExtensionItems",false)?;
                }
            }
            "offboard" => {
                self.staged = None;
                self.pending_change = None;
                self.wanted = false;
                self.p.paused = true;
                self.save()?;
                if Path::new("/Library/KanataGUI").exists() {
                    install::remove()?;
                }
                ensure!(
                    !Path::new("/Library/KanataGUI").exists() && control(b'?').is_err(),
                    "Removal incomplete"
                );
                let mut files = vec![
                    "settings.json".into(),
                    "privacy.json".into(),
                    "runtime.kbd".into(),
                    "candidate.kbd".into(),
                    "engine.new".into(),
                    "check.new".into(),
                    "update.new".into(),
                    "approval.kbd".into(),
                ];
                files.extend(RELEASES.engines.iter().flat_map(|e| {
                    [
                        format!("{}.zip", e.archive),
                        format!("{}.bin", e.sha),
                        format!("{}.bin", e.cmd_sha),
                    ]
                }));
                files.extend(RELEASES.drivers.iter().map(|d| format!("{}.pkg", d.sha)));
                for f in files {
                    let path = self.dir.join(f);
                    if path.try_exists()? {
                        fs::remove_file(path)?
                    }
                }
                let _ = fs::remove_dir(&self.dir);
                self.history_check = PrivacyCheck::default();
                self.p = Prefs::default();
                self.status(true);
                self.notice = "Removed managed components.".into();
                return Ok(());
            }
            _ => anyhow::bail!("Unknown action"),
        }
        self.save()
    }
}

mod profile;
fn rows(
    src: &str,
    overrides: &BTreeMap<String, bool>,
    connected: &BTreeSet<String>,
    native: &[profile::NativeDevice],
) -> Vec<Value> {
    let hashes = profile::excluded_hashes(src);
    let mut names = connected.clone();
    names.extend(profile::names(src).unwrap_or_default());
    names.extend(overrides.keys().cloned());
    names
        .into_iter()
        .filter(|n| watch::physical(n))
        .map(|name| {
            let selection = profile::enabled(src, &name);
            let matching = native.iter().filter(|d| d.name == name).collect::<Vec<_>>();
            let known = selection.is_ok()
                && (hashes.is_empty() || !connected.contains(&name) || !matching.is_empty());
            let enabled = overrides
                .get(&name)
                .copied()
                .unwrap_or_else(|| selection.unwrap_or(false));
            let blocked = matching
                .iter()
                .filter(|d| {
                    u64::from_str_radix(d.hash.trim_start_matches("0x"), 16)
                        .is_ok_and(|h| hashes.contains(&h))
                })
                .map(|d| &d.hash)
                .collect::<Vec<_>>();
            let locked = !blocked.is_empty();
            json!({
                "name": name, "connected": connected.contains(&name), "known": known,
                "hashLocked": locked, "blockedHashes": blocked, "byName": enabled,
                "enabled": enabled && !locked, "overridden": overrides.contains_key(&name)
            })
        })
        .collect()
}
fn stage(bin: &Path, dir: &Path, p: &Prefs, apply: bool) -> Result<()> {
    let path = Path::new(&p.config);
    let source = fs::read_to_string(path)?;
    check(bin, path)?;
    let rendered = profile::render(&source, &p.overrides)?;
    let result = watch::resolve(&rendered, path)?;
    let candidate = dir.join("candidate.kbd");
    atomic(&candidate, result.source.as_bytes())?;
    let tested = check(bin, &candidate);
    if tested.is_ok() && apply {
        fs::rename(&candidate, dir.join("runtime.kbd"))?;
    } else {
        fs::remove_file(candidate)?;
    }
    tested
}
#[derive(Deserialize)]
struct Request {
    action: String,
    #[serde(default)]
    value: String,
}
fn respond(msg: &str) -> Value {
    static MANAGER: std::sync::Mutex<Option<Manager>> = std::sync::Mutex::new(None);
    let mut guard = MANAGER.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let Some(home) = std::env::var_os("HOME") else {
            return json!({"error":"No home directory"});
        };
        match Manager::load(PathBuf::from(home).join("Library/Application Support/Kanata GUI")) {
            Ok(mut m) => {
                let home = PathBuf::from(std::env::var_os("HOME").unwrap());
                let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
                m.detect(&home, xdg.as_deref());
                *guard = Some(m)
            }
            Err(e) => {
                let m = Manager {
                    error: format!("Could not load saved settings: {e}"),
                    ..Manager::default()
                };
                return m.state();
            }
        }
    }
    let m = guard.as_mut().unwrap();
    let mut response = None;
    let result = (|| -> Result<()> {
        let req: Request = serde_json::from_str(msg)?;
        m.dispatch(&req.action, &req.value)?;
        if matches!(
            req.action.as_str(),
            "engine" | "driver" | "variant" | "localEngine" | "localDriver" | "planDriverUpdate"
        ) {
            let mut view = m.state();
            view["change"] = json!(m.pending_change);
            response = Some(view);
        } else if matches!(req.action.as_str(), "review" | "reviewKanata") {
            let (profile, hash) = install::review(&m.p)?;
            let mut view = m.state();
            view["profileReview"] = json!(profile);
            view["reviewHash"] = json!(hash);
            response = Some(view);
        }
        Ok(())
    })();
    if let Err(err) = result {
        m.error = format!("{err:#}");
        m.notice.clear()
    }
    response.unwrap_or_else(|| m.state())
}
use std::ffi::{c_char, CStr, CString};
/// # Safety
/// Pass a valid UTF-8 C string. Return the owned response with `kg_free`.
#[no_mangle]
pub unsafe extern "C" fn kg_request(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let text = unsafe { CStr::from_ptr(input) }.to_string_lossy();
    let response = std::panic::catch_unwind(|| respond(&text))
        .unwrap_or_else(|_| json!({"error":"Internal error"}));
    CString::new(response.to_string()).unwrap().into_raw()
}
/// # Safety
/// `ptr` must be null or an unreleased result of `kg_request`.
#[no_mangle]
pub unsafe extern "C" fn kg_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) })
    }
}
#[cfg(test)]
mod integration {
    use super::*;
    #[test]
    fn variant_selection() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("kg-variant-{}", std::process::id()));
        let mut m = Manager::load(dir.clone())?;
        m.installed_engine = m.p.engine.clone();
        m.installed_driver = m.p.driver.clone();
        assert!(m.matches());
        assert_eq!(m.state()["variant"], "Standard");
        m.select_variant("cmd_allowed")?;
        assert!(!m.matches());
        m.save()?;
        let mut saved = Manager::load(dir.clone())?;
        assert!(saved.p.cmd_allowed);
        assert!(saved.select_variant("anything").is_err());
        for e in &RELEASES.engines {
            assert_eq!(identify(&e.cmd_sha), Some((e.tag.as_str(), true)));
            assert_eq!(identify(&e.sha), Some((e.tag.as_str(), false)));
        }
        assert!(identify("unknown").is_none());
        let config = dir.join("sample.kbd");
        saved.p.config = config.display().to_string();
        atomic(&config, b"(defsrc a) (deflayer base a)")?;
        let (_, hash) = install::review(&saved.p)?;
        assert!(install::approved(&saved.p, &hash).is_ok());
        atomic(&config, b"(defsrc a) (deflayer base b)")?;
        assert!(install::approved(&saved.p, &hash).is_err());
        atomic(&config, b"( include other.kbd)")?;
        assert!(install::review(&saved.p).is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn driver_check_reports_receipt_not_selection() {
        let m = Manager {
            installed_driver: "9.0.0".into(),
            ..Default::default()
        };
        assert_eq!(m.state()["driverUpdate"]["installed"], "9.0.0");
        assert_eq!(m.state()["driverUpdate"]["checked"], false);
    }
    #[test]
    fn catalog_defaults() {
        let m = Manager::default();
        assert_eq!(m.p.engine, "1.13.0");
        assert_eq!(m.p.driver, "9.1.0");
        assert!(pair("1.13.0", "8.0.0").is_ok());
        assert!(pair("1.13.0", "6.2.0").is_err());
        assert_eq!(m.state()["engines"].as_array().unwrap().len(), 5);
        assert_eq!(
            m.state()["drivers"],
            serde_json::json!(["9.1.0", "9.0.0", "8.9.0", "8.8.0", "8.7.0"])
        );
        assert_eq!(m.state()["recommended"], "1.13.0");
    }
    #[test]
    fn decisions() {
        let mut m = Manager::default();
        m.choose("1.12.0").unwrap();
        assert_eq!(m.p.driver, "6.2.0");
        assert!(m.choose("dev").is_err());
        let state = m.state();
        assert_eq!(state["devices"], serde_json::json!([]));
        assert!(!state["running"].as_bool().unwrap());
        assert_eq!(state["drivers"].as_array().unwrap().len(), 5);
        m.choose_driver("8.9.0").unwrap();
        assert_eq!(m.p.engine, "1.13.0");
        m.choose("1.13.0-prerelease-1").unwrap();
        assert_eq!(m.p.driver, "8.9.0");
        m.choose_driver("6.2.0").unwrap();
        assert_eq!(m.p.engine, "1.12.0");
        m.choose("1.12.0").unwrap();
        m.choose_driver("6.2.0").unwrap();
        assert!(m.choose_driver("unknown").is_err());
        assert_eq!((&*m.p.engine, &*m.p.driver), ("1.12.0", "6.2.0"));
        for d in &RELEASES.drivers {
            m.choose_driver(&d.version).unwrap();
            assert!(pair(&m.p.engine, &m.p.driver).is_ok());
        }
    }
    #[test]
    fn tab_health_is_bounded_and_does_not_suppress_manual_refresh() {
        let mut m = Manager::default();
        assert!(m.force_health(false, "refresh", "tab"));
        m.last_health = Some(Instant::now());
        for action in ["refresh", "logs"] {
            assert!(Manager::passive(action, "tab"));
            assert!(!m.force_health(false, action, "tab"));
            assert!(m.force_health(false, action, ""));
            assert!(m.force_health(true, action, "tab"));
        }
        for action in ["wake", "onboarding", "resume", "install"] {
            assert!(m.force_health(false, action, "tab"));
        }
        m.last_health = Some(Instant::now() - Duration::from_secs(2));
        assert!(!Manager::passive("refresh", ""));
        assert!(m.force_health(false, "logs", "tab"));
    }
    #[test]
    fn actionable_start_failure() {
        let mut m = Manager::default();
        let message = m.startup_reason("engine: last exit code = 1", "");
        assert!(message.contains("code 1"));
        assert_eq!(m.state()["accessAction"], "access");
        m.startup_reason(
            "engine: last exit code = 1",
            "Input Monitoring: not granted at launch",
        );
        assert_eq!(m.state()["accessAction"], "input");
        m.startup_reason(
            "engine: last exit code = 1",
            "Accessibility: not granted at launch",
        );
        assert_eq!(m.state()["accessAction"], "access");
        m.startup_reason("engine: last exit code = 10", "");
        assert_eq!(m.state()["accessAction"], "");
    }
    #[test]
    fn preserves_pause() {
        let p = Prefs {
            auto_start: true,
            paused: true,
            config: "/fixture.kbd".into(),
            ..Prefs::default()
        };
        let s = serde_json::to_vec(&p).unwrap();
        let q: Prefs = serde_json::from_slice(&s).unwrap();
        assert!(!q.should_start());
    }
    #[test]
    fn bounded_socket_protocol() {
        let (a, mut b) = UnixStream::pair().unwrap();
        b.write_all(b"0").unwrap();
        assert!(!request(a, b'p').unwrap());
        let mut ans = [0];
        b.read_exact(&mut ans).unwrap();
        assert_eq!(ans, *b"p");
    }
}

#[cfg(test)]
#[test]
#[ignore = "Requires the verified fixture engine; no driver or remapping"]
fn native_fixture() -> Result<()> {
    let dir = std::env::current_dir()?.join("target/fixture");
    let exe = dir.join("kanata");
    ensure!(
        install::sha(&exe)? == RELEASES.engines[0].sha,
        "Unexpected test engine"
    );
    let root = dir.join("test profile");
    fs::create_dir_all(&root)?;
    let file = root.join("sample.kbd");
    let sub = root.join("keys.kbd");
    let src = "(defcfg process-unmapped-keys yes)\r\n(defsrc a)\r\n(include keys.kbd)\r\n";
    atomic(&file, src.as_bytes())?;
    atomic(&sub, b"(deflayer base b)\n")?;
    let mut p = Prefs {
        config: file.to_str().unwrap().into(),
        ..Prefs::default()
    };
    stage(&exe, &dir, &p, true)?;
    p.overrides.insert("Test Board".into(), false);
    stage(&exe, &dir, &p, true)?;
    let runtime = dir.join("runtime.kbd");
    let old = fs::read_to_string(&runtime)?;
    assert!(old.contains("macos-dev-names-exclude"));
    atomic(&sub, b"(deflayer base wrong-key\n")?;
    assert!(stage(&exe, &dir, &p, true).is_err());
    assert_eq!(fs::read_to_string(&runtime)?, old);
    assert_eq!(fs::read_to_string(&file)?, src);
    let list = output(exe.to_str().unwrap(), &["--list"])?;
    let names = profile::physical_names(&profile::table(&list));
    println!("Native devices: {names:?}");
    assert!(!names.is_empty());
    let mut m = Manager {
        dir: dir.clone(),
        p,
        ..Manager::default()
    };
    m.save()?;
    m = Manager::load(dir.clone())?;
    assert_eq!(m.p.config, file.to_str().unwrap());
    m.scan(false, true)?;
    assert!(!m.devices.is_empty());
    println!("HID: {}", m.state()["devices"]);
    let file = root.join("writeback.kbd");
    let src="(defcfg macos-dev-names-exclude (\"Controller\" ;; keep\r\n \"0x10934D68AB937837\"))\r\n(defsrc a)\r\n(deflayer base b)\r\n";
    atomic(&file, src.as_bytes())?;
    let prefs = Prefs {
        config: file.to_str().unwrap().to_string(),
        overrides: BTreeMap::from([("Test Board".into(), false)]),
        ..Prefs::default()
    };
    check(&exe, &file)?;
    let backup = writeback::commit(&prefs, &writeback::token(&prefs, src), |file| {
        check(&exe, file)
    })?;
    assert_eq!(fs::read_to_string(&backup)?, src);
    let saved = fs::read_to_string(&file)?;
    assert!(saved.contains("Test Board") && saved.contains("0x10934D68AB937837"));
    check(&exe, &file)?;
    println!("PASS: native mixed exclusions, validation, backup and readback");
    Ok(())
}
#[test]
fn unknown_filter_is_not_a_disabled_device() {
    let dev = rows(
        "(defcfg macos-dev-names-include (0x1234))",
        &BTreeMap::new(),
        &BTreeSet::from(["Keyboard".into()]),
        &[],
    );
    assert_eq!(dev[0]["known"], false);
}
#[test]
fn privacy_refresh_distinguishes_absent_stale_and_hidden() {
    let mut m = Manager::default();
    m.observe(16 | 1 | 32 | 4);
    assert_eq!(m.state()["access"], "on");
    m.observe(0);
    assert_eq!(m.state()["input"], "on");
    m.observe(16 | 3);
    assert_eq!(m.state()["input"], "stale");
    assert_eq!(m.state()["access"], "on");
    m.observe(32 | 64);
    assert_eq!(m.state()["access"], "unknown");
    assert_eq!(m.state()["managerStale"], true);
    m.observe(32 | 8);
    assert_eq!(m.state()["managerStale"], false);
    assert_eq!(m.state()["access"], "off");
    m.observe(16);
    assert_eq!(m.state()["input"], "unknown");
}
#[test]
fn editor_prefers_association() {
    assert_eq!(
        editor_flags(Path::new("/tmp/Space Name.kbd")),
        &["", "-t", "-e"]
    );
    assert_eq!(editor_flags(Path::new("/tmp/other.command")), &["-t", "-e"]);
}
#[test]
fn privacy_history_is_not_live() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("kg-grants-{}", std::process::id()));
    let mut m = Manager::load(dir.clone())?;
    m.installed_engine = m.p.engine.clone();
    m.installed_driver = m.p.driver.clone();
    m.identity = Some((11, 21));
    m.observe(128 | 17 | 36);
    m.remember(true);
    assert_eq!(m.state()["privacyReady"], true);
    m.save_history()?;
    let mut n = Manager::load(dir.clone())?;
    n.installed_engine = m.installed_engine;
    n.installed_driver = m.installed_driver;
    n.identity = m.identity;
    assert_eq!(n.state()["lastCheck"]["bits"], 5);
    assert_eq!(
        n.state()["privacyReady"],
        false,
        "restored observations are not live"
    );
    let mut legacy = serde_json::to_value(&n.history_check)?;
    legacy["manual"] = json!(true);
    fs::write(dir.join("privacy.json"), serde_json::to_vec(&legacy)?)?;
    assert_eq!(Manager::load(dir.clone())?.history_check.bits, 0);
    assert!(n.history_check.at > 0);
    assert_eq!(n.state()["livePrivacy"], 0);
    assert_eq!(n.state()["input"], "unknown");
    n.observe(0);
    n.remember(true);
    assert_eq!(n.state()["lastCheck"]["bits"], 5);
    assert_eq!(n.state()["privacyReady"], false);
    n.observe(128 | 17 | 36);
    n.remember(true);
    assert_eq!(n.state()["privacyReady"], true);
    n.choose_driver("6.2.0")?;
    assert_eq!(n.state()["privacyReady"], false);
    n.choose("1.13.0")?;
    n.p.cmd_allowed = true;
    assert_eq!(n.state()["privacyReady"], false);
    n.p.cmd_allowed = false;
    n.identity = Some((12, 21));
    assert_eq!(n.state()["privacyReady"], false);
    n.observe(128 | 17);
    n.remember(true);
    assert_eq!(n.history_check.bits, 1);
    n.observe(128 | 36);
    n.remember(false);
    assert_eq!(n.history_check.bits, 5);
    assert_eq!(
        n.state()["privacyReady"],
        false,
        "two separate old readings are not live"
    );
    n.observe(128 | 16 | 2);
    n.remember(false);
    assert_eq!(n.state()["privacyReady"], false);
    fs::remove_dir_all(dir)?;
    Ok(())
}
#[test]
fn no_implicit_permissions() {
    let m = Manager::default();
    assert_eq!(m.state()["input"], "unknown");
    assert_eq!(m.state()["access"], "unknown");
}
#[cfg(test)]
mod feedback_tests {
    use super::*;
    #[test]
    fn update_checks_persist_across_launches() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("kg-checks-{}", std::process::id()));
        fs::create_dir(&dir)?;
        assert!(Manager::load(dir.clone())?.p.update_checks);
        fs::write(dir.join("settings.json"), br#"{"interval":30}"#)?;
        let mut m = Manager::load(dir.clone())?;
        assert_eq!(m.state()["kanataUpdate"]["enabled"], true);
        for enabled in [false, true] {
            m.dispatch("updateChecks", &enabled.to_string())?;
            assert_eq!(m.state()["kanataUpdate"]["enabled"], enabled);
            m = Manager::load(dir.clone())?;
            assert_eq!(m.state()["kanataUpdate"]["enabled"], enabled);
            assert_eq!(m.p.interval, 30);
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn update_intervals_and_restart_feedback() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("kg-interval-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let mut m = Manager::load(dir.clone())?;
        m.p.interval = 2;
        m.save()?;
        let mut m = Manager::load(dir.clone())?;
        assert_eq!(m.p.interval, 5);
        for seconds in [5, 10, 15, 30, 45, 60] {
            m.act("interval", &seconds.to_string())?;
            assert_eq!(Manager::load(dir.clone())?.p.interval, seconds);
        }
        for invalid in ["4", "61", "-1", "x"] {
            assert!(m.act("interval", invalid).is_err());
        }
        assert_eq!(m.p.interval, 60);
        fs::remove_dir_all(dir)?;
        assert_eq!(start_notice(false), "Kanata is running.");
        assert_eq!(
            start_notice(true),
            "Kanata restarted successfully with the new settings."
        );
        Ok(())
    }
    #[test]
    fn common_paths_and_custom_choice() {
        let home = std::env::temp_dir().join(format!("kg-detection-{}", std::process::id()));
        let dir = home.join("Library/Application Support/Kanata GUI");
        let native = home.join("Library/Application Support/kanata/kanata.kbd");
        let dot = home.join(".config/kanata/kanata.kbd");
        fs::create_dir(&home).unwrap();
        for f in [&native, &dot] {
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, "example").unwrap();
        }
        let mut m = Manager::load(dir.clone()).unwrap();
        m.detect(&home, None);
        assert_eq!(m.p.config, dot.to_str().unwrap());
        assert!(!m.wanted && !m.p.should_start());
        m.p.config.clear();
        fs::remove_file(dot).unwrap();
        m.detect(&home, None);
        assert_eq!(m.p.config, native.to_str().unwrap());
        m.p.config = "/explicit/unmounted.kbd".into();
        m.save().unwrap();
        let mut m = Manager::load(dir).unwrap();
        m.detect(&home, None);
        assert_eq!(m.p.config, "/explicit/unmounted.kbd");
        fs::remove_dir_all(home).unwrap();
    }
    #[test]
    fn access_for_engine_not_ui() {
        let raw="tccd kTCCServiceListenEvent Resp:{euid=0, binary_path=/Library/KanataGUI/kanata}, ReqResult(Auth Right: Allowed (System Set),\ntccd kTCCServiceAccessibility Resp:{euid=0, binary_path=/Library/KanataGUI/kanata}, ReqResult(Auth Right: Unknown (None),\ntccd kTCCServiceAccessibility Resp:{euid=501, binary_path=/Applications/KanataGUI}, ReqResult(Auth Right: Allowed (System Set),";
        let t = diagnostics::tcc(raw);
        assert!(t.contains("Accessibility: not granted"));
        assert!(t.contains("Input Monitoring: allowed"));
        assert!(!t.contains("euid"));
        assert!(diagnostics::tcc("unrelated").is_empty());
    }
    #[test]
    fn bounded_logs() {
        let mut m = Manager::default();
        for i in 0..310 {
            m.record(&format!("test {i}"))
        }
        assert_eq!(m.history.len(), 200);
        assert!(m.history.back().unwrap().ends_with("test 309"));
    }
    #[test]
    fn no_triggered_remap() {
        let xml = diagnostics::registration("local.kg.test");
        assert!(xml.contains("--macos-request-permissions"));
        assert!(!xml.contains("--cfg"));
        assert!(xml.contains("/Library/KanataGUI/kanata"));
    }
}
#[cfg(test)]
mod devices_v3 {
    use super::*;
    #[test]
    fn full_native_table() {
        let d=profile::table("hash vendor_id product_id product_key\n0x00ABC 0 2 K Board\n0x00ABC 0 2 K Board\n0x1234 1 5 Karabiner DriverKit VirtualHIDKeyboard 1.8.0\nConfiguration example:\n0x99 2 3 Extra");
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].hash, "0x00ABC");
        assert_eq!(d[0].vendor, "0");
        assert_eq!(d[1].product, "2");
        assert!(d[2].virtual_device);
        let m = Manager {
            native: d,
            ..Default::default()
        };
        let state = m.state();
        assert_eq!(state["native"][1]["name"], "K Board");
        assert_eq!(state["native"][2]["virtualDevice"], true);
    }
    #[test]
    fn selection_is_not_validation() {
        let mut m = Manager::default();
        m.p.config = "/a.kbd".into();
        for val in [None, Some(false), Some(true)] {
            m.valid = val;
            assert_eq!(m.state()["selected"], true);
        }
        m.p.config.clear();
        assert_eq!(m.state()["selected"], false);
    }

    #[test]
    fn mixed_hash_exclusions() -> Result<()> {
        let src = r#"(defcfg macos-dev-names-exclude ("Controller" ;; preserve this
 "0x10934D68AB937837"))"#;
        let devices = profile::table("0x10934D68AB937837 1 2 Keyboard\n0x123 3 4 Planck");
        let changed = profile::save_render(src, &BTreeMap::from([("Planck".to_string(), false)]))?;
        assert!(changed.contains("\"0x10934D68AB937837\""));
        assert_eq!(profile::names(&changed)?, ["Controller", "Planck"]);
        let result = rows(
            src,
            &BTreeMap::new(),
            &BTreeSet::from(["Keyboard".into(), "Planck".into()]),
            &devices,
        );
        assert_eq!(result[1]["hashLocked"], true);
        assert_eq!(result[1]["enabled"], false);
        assert_eq!(result[2]["enabled"], true);
        assert_eq!(result[2]["known"], true);
        Ok(())
    }
    #[test]
    fn narrow_patch() {
        let src="(defcfg linux-dev-names-exclude (\"Other\") macos-dev-names-exclude (\"Foo\" ;; note\r\n \"Bar\"))\r\n(defsrc a)";
        let changes = BTreeMap::from([("Foo".into(), true), ("New Board".into(), false)]);
        let edited = profile::save_render(src, &changes).unwrap();
        assert!(edited.contains("linux-dev-names-exclude (\"Other\")"));
        assert!(edited.contains(";; note\r\n"));
        assert_eq!(profile::names(&edited).unwrap(), ["Bar", "New Board"]);
        for bad in [
            "(defcfg)",
            "(defcfg macos-dev-names-include (Foo))",
            "(defcfg macos-dev-names-exclude $list)",
            "(defcfg macos-dev-names-exclude (0x1234))",
            "(defcfg macos-dev-names-exclude (Foo) macos-dev-names-exclude (Bar))",
            "(include other.kbd) (defcfg macos-dev-names-exclude (Foo))",
            "(  include other.kbd) (defcfg macos-dev-names-exclude (Foo))",
            "( ;; comment\n platform (linux) (defsrc a)) (defcfg macos-dev-names-exclude (Foo))",
        ] {
            assert!(profile::save_render(bad, &changes).is_err(), "{bad}")
        }
    }
    #[test]
    fn protected_writes() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("kg-write-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let file = dir.join("layout.kbd");
        let orig = "(defcfg macos-dev-names-exclude (\"Keyboard\"))";
        fs::write(&file, orig)?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
        let p = Prefs {
            config: file.to_str().unwrap().into(),
            overrides: BTreeMap::from([("Test Board".into(), false)]),
            ..Prefs::default()
        };
        let key = writeback::token(&p, orig);
        assert!(!key.is_empty());
        assert!(writeback::commit(&p, "stale", |_| Ok(())).is_err());
        assert!(writeback::commit(&p, &key, |_| anyhow::bail!("invalid")).is_err());
        assert_eq!(fs::read_to_string(&file)?, orig);
        let backup = writeback::commit(&p, &key, |_| Ok(()))?;
        assert_eq!(fs::read_to_string(backup)?, orig);
        assert!(fs::read_to_string(&file)?.contains("Test Board"));
        assert!(writeback::commit(&p, &key, |_| Ok(())).is_err());
        let link = dir.join("link.kbd");
        std::os::unix::fs::symlink(&file, &link)?;
        let linkprefs = Prefs {
            config: link.to_str().unwrap().into(),
            ..p
        };
        assert!(writeback::token(&linkprefs, orig).is_empty());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
