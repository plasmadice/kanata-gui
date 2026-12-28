use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
pub const BIN: &str = "/Library/KanataGUI/kanata";
pub const PKG: &str = "org.pqrs.Karabiner-DriverKit-VirtualHIDDevice";
const ACT:&str="/Applications/.Karabiner-VirtualHIDDevice-Manager.app/Contents/MacOS/Karabiner-VirtualHIDDevice-Manager";
const DAEMON:&str="/Library/Application Support/org.pqrs/Karabiner-DriverKit-VirtualHIDDevice/Applications/Karabiner-VirtualHIDDevice-Daemon.app/Contents/MacOS/Karabiner-VirtualHIDDevice-Daemon";
fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
fn jobs(uid: u32, runtime: &str) -> String {
    let mut result = String::new();
    let owner = uid.to_string();
    for (name, args, start, keep) in [
        (
            "engine",
            vec![BIN, "--quiet", "--no-wait", "--nodelay", "--cfg", runtime],
            false,
            false,
        ),
        (
            "control",
            vec!["/Library/KanataGUI/kg-control", &owner],
            true,
            true,
        ),
        ("vhid", vec![DAEMON], true, true),
        ("activate", vec![ACT, "forceActivate"], true, false),
    ] {
        let label = format!("dev.kanata-gui.{name}");
        let strings = args
            .into_iter()
            .map(|s| {
                format!(
                    "<string>{}</string>",
                    s.replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;")
                )
            })
            .collect::<String>();
        let throttle = if name == "engine" {
            "<key>ThrottleInterval</key><integer>1</integer><key>StandardErrorPath</key><string>/Library/KanataGUI/engine.log</string><key>StandardOutPath</key><string>/Library/KanataGUI/engine.log</string>"
        } else {
            ""
        };
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>Label</key><string>{label}</string><key>ProgramArguments</key><array>{strings}</array><key>RunAtLoad</key><{start}/>{throttle}<key>KeepAlive</key><{keep}/></dict></plist>"#
        );
        result.push_str(&format!(
            "printf '%s' {} > \"$stage/{label}.plist\"\nplutil -lint \"$stage/{label}.plist\"\n",
            q(&xml)
        ));
    }
    result
}
pub fn sha(p: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    Ok(format!("{:x}", Sha256::digest(fs::read(p)?)))
}
pub(super) fn download(url: &str, dest: &Path, hash: &str) -> Result<()> {
    if sha(dest).is_ok_and(|s| s == hash) {
        return Ok(());
    }
    let temp = dest.with_extension("part");
    let fd = fs::File::create_new(&temp)?;
    let result = Command::new("/usr/bin/curl")
        .args(["-q", "-fsSL", "--proto", "=https", "--max-time", "120", url])
        .stdout(fd)
        .status();
    if !result.is_ok_and(|s| s.success()) || sha(&temp)? != hash {
        fs::remove_file(temp)?;
        anyhow::bail!("Download or SHA-256 verification failed: {url}")
    }
    fs::rename(temp, dest)?;
    Ok(())
}
impl Engine {
    pub(super) fn hash(&self, cmd: bool) -> &str {
        if cmd {
            &self.cmd_sha
        } else {
            &self.sha
        }
    }
    pub(super) fn url(&self) -> String {
        format!(
            "https://github.com/jtroo/kanata/releases/download/v{}/macos-binaries-arm64.zip",
            self.tag
        )
    }
}
fn engine_file(dir: &Path, e: &Engine, cmd: bool) -> Result<PathBuf> {
    let hash = e.hash(cmd);
    let engine = dir.join(if cmd { "check.new" } else { "engine.new" });
    let cached = dir.join(format!("{hash}.bin"));
    let bytes = if cached.try_exists()? {
        fs::read(cached)?
    } else {
        let zip = dir.join(format!("{}.zip", e.archive));
        download(&e.url(), &zip, &e.archive)?;
        unpack(&zip, cmd)?
    };
    write_engine(engine, e, cmd, &bytes)
}
pub(super) fn unpack(zip: &Path, cmd: bool) -> Result<Vec<u8>> {
    let out = Command::new("/usr/bin/unzip")
        .arg("-p")
        .arg(zip)
        .arg(if cmd {
            "kanata_macos_cmd_allowed_arm64"
        } else {
            "kanata_macos_arm64"
        })
        .output()?;
    ensure!(out.status.success(), "Expected arm64 engine missing");
    Ok(out.stdout)
}
pub(super) fn write_engine(
    engine: PathBuf,
    e: &Engine,
    cmd: bool,
    bytes: &[u8],
) -> Result<PathBuf> {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;
    ensure!(
        format!("{:x}", Sha256::digest(bytes)) == e.hash(cmd),
        "Unexpected Kanata executable"
    );
    atomic(&engine, bytes)?;
    fs::set_permissions(&engine, fs::Permissions::from_mode(0o700))?;
    let banner = Command::new(&engine).arg("--version").output()?;
    ensure!(
        banner.status.success()
            && String::from_utf8_lossy(&banner.stdout).trim() == format!("kanata {}", e.version),
        "Unexpected release banner"
    );
    Ok(engine)
}

const PROFILE: &str = "/Library/KanataGUI/approved.kbd";
pub const RECEIPT: &str = "/Library/KanataGUI/approved.sha256";
pub(super) fn review(p: &Prefs) -> Result<(String, String)> {
    use sha2::{Digest, Sha256};
    ensure!(
        p.cmd_allowed && !p.config.is_empty(),
        "Choose a config before setting up cmd_allowed."
    );
    let source = profile::render(&fs::read_to_string(&p.config)?, &p.overrides)?;
    // No external profile may introduce unreviewed commands after authorization.
    ensure!(!source.split(|c:char|!c.is_ascii_alphanumeric() && c!='-').any(|w|w.eq_ignore_ascii_case("include")),"cmd_allowed requires a self-contained profile without include directives. Use Standard for includes.");
    let hash = format!("{:x}", Sha256::digest(source.as_bytes()));
    Ok((source, hash))
}
pub(super) fn approved(p: &Prefs, expected: &str) -> Result<String> {
    let (text, digest) = review(p)?;
    ensure!(
        digest == expected,
        "The command profile changed. Pause and approve it again in Kanata Components."
    );
    Ok(text)
}
impl Manager {
    pub(super) fn load_component(&mut self, path: &Path, driver: bool) -> Result<bool> {
        use sha2::{Digest, Sha256};
        ensure!(
            path.is_absolute() && fs::symlink_metadata(path)?.is_file(),
            "Choose a regular file."
        );
        const MAX: u64 = 64 * 1024 * 1024;
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(MAX + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            !bytes.is_empty() && bytes.len() as u64 <= MAX,
            "Choose a nonempty file up to 64 MB."
        );
        let hash = format!("{:x}", Sha256::digest(&bytes));
        self.ensure_dir()?;
        if let Some(e) = RELEASES
            .engines
            .iter()
            .find(|e| e.archive == hash || e.sha == hash || e.cmd_sha == hash)
        {
            ensure!(!driver, "Choose a driver package, not a Kanata engine.");
            let suffix = if e.archive == hash { "zip" } else { "bin" };
            atomic(&self.dir.join(format!("{hash}.{suffix}")), &bytes)?;
            self.choose(&e.tag)?;
            if hash != e.archive {
                self.p.cmd_allowed = hash == e.cmd_sha;
            }
            let kind = variant(self.p.cmd_allowed);
            self.notice = format!(
                "Verified Kanata {} {kind}. Matched driver {}. Nothing installed.",
                e.tag, self.p.driver
            );
            return Ok(true);
        } else if let Some(d) = RELEASES.drivers.iter().find(|d| d.sha == hash) {
            ensure!(driver, "Choose a Kanata engine, not a driver package.");
            atomic(&self.dir.join(format!("{hash}.pkg")), &bytes)?;
            self.choose_driver(&d.version)?;
            self.notice = format!(
                "Verified driver {}. Matched Kanata {}. Nothing installed.",
                d.version, self.p.engine
            );
            return Ok(true);
        } else if driver {
            ensure!(bytes.starts_with(b"xar!"), "Choose a driver .pkg file.");
            let name = path.to_str().context("Invalid package path")?;
            let sig = output("/usr/sbin/pkgutil", &["--check-signature", name])?;
            ensure!(
                sig.lines()
                    .any(|s| s.contains("Developer ID Installer:") && s.contains("(G43BCU2T37)")),
                "Unexpected package publisher. Not installed."
            );
            output("/usr/sbin/spctl", &["-a", "-t", "install", name])?;
            self.notice="Publisher and Gatekeeper checks passed. Unlisted package: compatibility unknown, not installed.".into();
        } else {
            // Never run an unknown binary, even for --version.
            let name = path.to_str().context("Invalid binary path")?;
            let info = output("/usr/bin/file", &["-b", name])?;
            ensure!(
                info.contains("Mach-O") && info.contains("executable arm64"),
                "Choose an Apple Silicon executable, a catalog Kanata ZIP or a driver .pkg."
            );
            output("/usr/bin/codesign", &["--verify", "--strict", name])
                .context("Invalid or missing signature. Not run.")?;
            self.notice="Signed arm64 executable. Not in the catalog: identity and compatibility unknown, not run or installed.".into();
        }
        Ok(false)
    }
}

pub fn prepare(dir: &Path, e: &Engine, d: &Driver, cmd: bool) -> Result<(PathBuf, PathBuf)> {
    let engine = engine_file(dir, e, cmd)?;
    Ok((engine, driver_file(dir, d)?))
}
fn driver_file(dir: &Path, d: &Driver) -> Result<PathBuf> {
    let pkg = dir.join(format!("{}.pkg", d.sha));
    download(&format!("https://github.com/pqrs-org/Karabiner-DriverKit-VirtualHIDDevice/releases/download/v{0}/Karabiner-DriverKit-VirtualHIDDevice-{0}.pkg",d.version),&pkg,&d.sha)?;
    Ok(pkg)
}

pub(super) fn update_script(
    dir: &Path,
    old: &Prefs,
    target: &Prefs,
    approval: &str,
) -> Result<String> {
    let (previous, old_driver) = pair(&old.engine, &old.driver)?;
    let (engine, driver) = pair(&target.engine, &target.driver)?;
    let header = prelude(unsafe { libc::getuid() })?;
    let mut packages = String::new();
    if old_driver.version != driver.version {
        let pkg = driver_file(dir, driver).context("Could not verify the new driver package")?;
        let backup = driver_file(dir, old_driver)
            .context("Could not prepare the current driver for recovery. Nothing installed.")?;
        packages = format!(
            "pkg={}\noldpkg={}\ndhash={}\noldhash_driver={}",
            q(&pkg.to_string_lossy()),
            q(&backup.to_string_lossy()),
            q(&driver.sha),
            q(&old_driver.sha)
        );
    }
    Ok(format!("{header}\n{packages}\nengine={}\nehash={}\noldhash={}\nversion={}\noldversion={}\nphash={}\n{}",
        q(&dir.join("update.new").to_string_lossy()), q(engine.hash(target.cmd_allowed)), q(previous.hash(old.cmd_allowed)),
        q(&driver.version), q(&old_driver.version), q(approval), include_str!("../macos/update.sh")))
}
pub(super) fn admin(script: &str) -> Result<()> {
    let o = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "do shell script (item 1 of argv) with administrator privileges",
            "-e",
            "end run",
            script,
        ])
        .output()?;
    ensure!(
        o.status.success(),
        "Setup did not complete: {}",
        String::from_utf8_lossy(&o.stderr)
            .chars()
            .take(500)
            .collect::<String>()
    );
    Ok(())
}
fn prelude(uid: u32) -> Result<String> {
    ensure!(uid >= 501, "Requires a regular macOS user");
    Ok(format!(
        "owner={uid}\n{}\n",
        include_str!("../macos/preflight.sh")
    ))
}
pub fn install(dir: &Path, p: &Prefs, approval: &str) -> Result<()> {
    let version = &p.driver;
    let (e, d) = pair(&p.engine, version)?;
    let profile = if p.cmd_allowed {
        Some(approved(p, approval)?)
    } else {
        ensure!(approval.is_empty(), "Unexpected command authorization");
        None
    };
    let uid = unsafe { libc::getuid() };
    let script = prelude(uid)?;
    let control = std::env::current_exe()?.with_file_name("kg-control");
    let hash = option_env!("KG_CONTROL_SHA").context("Use the packaged app, not cargo run")?;
    ensure!(
        sha(&control)? == hash,
        "Control helper changed. Rebuild the application."
    );
    let (engine, pkg) = prepare(dir, e, d, p.cmd_allowed)?;
    let candidate = dir.join("approval.kbd");
    let (runtime, ehash) = if let Some(text) = profile {
        atomic(&candidate, text.as_bytes())?;
        let result = check(&engine, &candidate);
        if result.is_err() {
            let _ = fs::remove_file(&candidate);
            result?;
        }
        (PathBuf::from(PROFILE), &e.cmd_sha)
    } else {
        (dir.join("runtime.kbd"), &e.sha)
    };
    let path = |p: &Path| q(&p.to_string_lossy());
    let cmd = format!(
        "{script}\n{}\nengine={}\npkg={}\ncontrol={}\nehash={}\ndhash={}\nchash={}\nversion={}\nprofile={}\nphash={}\n{}",
        jobs(uid, &runtime.to_string_lossy()),
        path(&engine),
        path(&pkg),
        path(&control),
        q(ehash),
        q(&d.sha),
        q(hash),
        q(version),path(&candidate),q(approval),
        include_str!("../macos/setup.sh")
    );
    let result = admin(&cmd);
    if p.cmd_allowed {
        let _ = fs::remove_file(candidate);
    }
    fs::remove_file(engine)?;
    result?;
    Ok(())
}
pub fn capture(dir: &Path) -> Result<()> {
    let uid = unsafe { libc::getuid() };
    let script = prelude(uid)?;
    let plists = jobs(uid, &dir.join("runtime.kbd").to_string_lossy());
    admin(&format!(
        "{script}\n{plists}\n{}",
        include_str!("../macos/capture.sh")
    ))
}
pub fn remove() -> Result<()> {
    let script = prelude(unsafe { libc::getuid() })?;
    admin(&format!("{script}\n{}", include_str!("../macos/remove.sh")))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinned_choice() {
        assert!(pair("../kanata", "9.0.0").is_err());
        for e in &RELEASES.engines {
            assert!(RELEASES.drivers.iter().any(|v| v.protocol == e.protocol));
        }
    }
    #[test]
    fn fixed_jobs() {
        let s = jobs(501, "/Users/A & B/runtime.kbd");
        assert!(s.contains("<string>/Users/A &amp; B/runtime.kbd</string>"));
        assert!(s.contains("/Library/KanataGUI/kanata"));
        assert_eq!(s.matches("/Library/KanataGUI/engine.log").count(), 2);
        assert_eq!(s.matches("<string>--quiet</string>").count(), 1);
        assert!(s.contains("<string>501</string>"));
        assert_eq!(s.matches("<key>Label</key>").count(), 4);
        assert!(s.contains("<key>RunAtLoad</key><false/>"));
    }
    #[test]
    fn paths_are_literal() {
        let x = "Jane's $(false) `false` & stuff";
        let out = Command::new("/bin/sh")
            .args(["-ec", &format!("printf %s {}", q(x))])
            .output()
            .unwrap();
        assert_eq!(out.stdout, x.as_bytes());
    }
}
#[cfg(test)]
#[test]
#[ignore = "Requires approved pinned assets in target/fixture; no elevation"]
fn staged_assets() -> Result<()> {
    let dir = std::env::current_dir()?.join("target/fixture");
    let (e, d) = pair("1.13.0", "9.1.0")?;
    std::fs::copy(
        dir.join("engine.zip"),
        dir.join(format!("{}.zip", e.archive)),
    )?;
    std::fs::copy(dir.join("driver.pkg"), dir.join(format!("{}.pkg", d.sha)))?;
    let (binary, pkg) = prepare(&dir, e, d, false)?;
    assert_eq!(sha(&binary)?, e.sha);
    assert_eq!(sha(&pkg)?, d.sha);
    let (command, _) = prepare(&dir, e, d, true)?;
    assert_eq!(sha(&command)?, e.cmd_sha);
    for driver in RELEASES
        .drivers
        .iter()
        .take(5)
        .chain(RELEASES.drivers.iter().filter(|d| d.version == "6.2.0"))
    {
        let engine = RELEASES
            .engines
            .iter()
            .filter(|e| e.protocol == driver.protocol)
            .min_by_key(|e| e.tag.contains('-'))
            .unwrap();
        for commands in [false, true] {
            let (exe, package) = prepare(&dir, engine, driver, commands)?;
            assert_eq!(identify(&sha(&exe)?), Some((engine.tag.as_str(), commands)));
            assert_eq!(sha(&package)?, driver.sha);
        }
        println!("{} / {}: staged both variants", engine.tag, driver.version);
    }
    let protected = jobs(501, PROFILE);
    let cmd_plists = format!("set -eu\nstage={}\n{}", q(dir.to_str().unwrap()), protected);
    assert!(Command::new("/bin/sh")
        .args(["-c", &cmd_plists])
        .status()?
        .success());
    let extracted = Command::new("/usr/bin/plutil")
        .args(["-extract", "ProgramArguments.5", "raw", "-o", "-"])
        .arg(dir.join("dev.kanata-gui.engine.plist"))
        .output()?;
    assert!(extracted.status.success());
    assert_eq!(String::from_utf8(extracted.stdout)?.trim(), PROFILE);
    assert!(protected.contains("<string>/Library/KanataGUI/approved.kbd</string>"));
    assert!(!protected.contains("runtime.kbd"));
    let cmd = format!(
        "set -eu\nstage={}\n{}",
        q(dir.to_str().unwrap()),
        jobs(501, "/Users/A & B's/runtime.kbd")
    );
    ensure!(
        Command::new("/bin/sh")
            .args(["-c", &cmd])
            .status()?
            .success(),
        "plutil validation error"
    );
    for script in [
        include_str!("../macos/setup.sh"),
        include_str!("../macos/remove.sh"),
    ] {
        let full = format!("{}\n{}", prelude(501)?, script);
        ensure!(
            Command::new("/bin/sh")
                .args(["-nc", &full])
                .status()?
                .success(),
            "installer syntax"
        );
    }
    Ok(())
}
#[cfg(test)]
#[test]
#[ignore = "Requires pinned fixture zips; no setup or remapping"]
fn local_components() -> Result<()> {
    let fixtures = std::env::current_dir()?.join("target/fixture");
    let dir = fixtures.join(format!("local-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let mut m = Manager::load(dir.clone())?;
    let config = dir.join("cmd.kbd");
    let text = b"(defcfg danger-enable-cmd yes)\n(defsrc a)\n(deflayer base (cmd /usr/bin/true))\n";
    atomic(&config, text)?;
    m.p.config = config.display().to_string();
    m.p.paused = true;
    let runtime = dir.join("runtime.kbd");
    atomic(&runtime, b"untouched")?;
    let pkg = fixtures.join("driver.pkg");
    m.choose("1.12.0")?;
    m.plan_change("localDriver", pkg.to_str().unwrap())?;
    assert_eq!(m.p.engine, "1.12.0");
    let proposed = m.pending_change.take().unwrap();
    assert_eq!(proposed.driver, "9.1.0");
    assert_eq!(proposed.engine, "1.13.0");
    assert!(m.load_component(&pkg, false).is_err());
    m.load_component(&pkg, true)?;
    assert_eq!(m.p.driver, "9.1.0");
    assert_eq!(m.p.engine, "1.13.0");
    let (latest, driver) = pair(&m.p.engine, &m.p.driver)?;
    assert_eq!(sha(&dir.join(format!("{}.pkg", driver.sha)))?, driver.sha);
    m.load_component(&fixtures.join("kanata"), false)?;
    let (file, _) = prepare(&dir, latest, driver, false)?;
    assert_eq!(sha(&file)?, latest.sha);
    assert!(!dir.join(format!("{}.zip", latest.archive)).exists());
    let unknown = dir.join("unlisted");
    atomic(&unknown, b"not a program")?;
    assert!(m.load_component(&unknown, false).is_err());
    m.plan_change("localEngine", "/usr/bin/true")?;
    assert!(m.pending_change.is_none());
    assert!(m.notice.contains("not run"));
    assert_eq!(m.p.engine, latest.tag);
    for e in &RELEASES.engines {
        let zip = fixtures.join(format!("{}.zip", e.archive));
        m.load_component(&zip, false)?;
        assert_eq!(m.p.engine, e.tag);
        assert!(check(&engine_file(&dir, e, false)?, &config).is_err());
        let cmd = Command::new("/usr/bin/unzip")
            .arg("-p")
            .arg(zip)
            .arg("kanata_macos_cmd_allowed_arm64")
            .output()?;
        let raw = dir.join("renamed");
        atomic(&raw, &cmd.stdout)?;
        m.load_component(&raw, false)?;
        assert!(m.p.cmd_allowed);
        assert!(m.notice.contains("cmd_allowed"));
        assert_eq!(sha(&dir.join(format!("{}.bin", e.cmd_sha)))?, e.cmd_sha);
        let bin = engine_file(&dir, e, m.p.cmd_allowed)?;
        assert_eq!(sha(&bin)?, e.cmd_sha);
        check(&bin, &config)?;
        m.select_variant("Standard")?;
        assert!(check(&engine_file(&dir, e, false)?, &config).is_err());
        assert!(m.p.paused && !m.running && m.valid.is_none());
        println!(
            "{}: standard rejected cmd, cmd_allowed accepted; separate validation",
            e.tag
        );
    }
    // A renamed command-capable binary cannot replace the installable engine.
    let standard = dir.join(format!("{}.bin", latest.sha));
    fs::copy(dir.join(format!("{}.bin", latest.cmd_sha)), standard)?;
    assert!(prepare(&dir, latest, driver, false).is_err());
    assert_eq!(fs::read(&config)?, text);
    assert_eq!(fs::read(runtime)?, b"untouched");
    fs::remove_dir_all(dir)?;
    Ok(())
}
