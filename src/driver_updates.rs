use super::*;
use semver::Version;
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct Check {
    lifetime: Arc<()>,
    pending: Option<std::thread::JoinHandle<Result<Feed>>>,
    result: Option<Result<Feed>>,
}

const REPO: &str = "pqrs-org/Karabiner-DriverKit-VirtualHIDDevice";

pub(super) struct Feed(Vec<Value>);

pub(super) fn fetch(lifetime: Weak<()>) -> Result<Feed> {
    let mut releases = Vec::new();
    for page in 1..=10 {
        ensure!(lifetime.upgrade().is_some(), "Driver check cancelled");
        let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=100&page={page}");
        let data = output(
            "/usr/bin/curl",
            &[
                "-q",
                "-fsS",
                "--proto",
                "=https",
                "--max-time",
                "15",
                "--max-filesize",
                "8388608",
                "-A",
                "kanata-gui",
                &url,
            ],
        )
        .context("Could not check driver releases on GitHub. Check your connection and retry.")?;
        let batch: Vec<Value> =
            serde_json::from_str(&data).context("Invalid driver release response. Retry later.")?;
        let done = batch.len() < 100;
        // Keep only catalog matches, not the entire GitHub history on every tick.
        for item in batch {
            ensure!(
                item["draft"].is_boolean() && item["prerelease"].is_boolean(),
                "Invalid driver release flags. Retry later."
            );
            let tag = item["tag_name"]
                .as_str()
                .context("Missing driver release tag. Retry later.")?;
            if RELEASES
                .drivers
                .iter()
                .any(|d| Some(d.version.as_str()) == tag.strip_prefix('v'))
            {
                releases.push(item);
                ensure!(
                    releases.len() <= RELEASES.drivers.len(),
                    "Ambiguous driver releases. Retry later."
                );
            }
        }
        if done {
            return Ok(Feed(releases));
        }
    }
    anyhow::bail!("Too many driver releases. Update Kanata GUI.")
}

fn stable(tag: &str) -> Result<Version> {
    let version =
        Version::parse(tag).context("Invalid driver version. Check Kanata Components.")?;
    ensure!(
        version.pre.is_empty() && version.build.is_empty(),
        "Unsupported driver version. Check Kanata Components."
    );
    Ok(version)
}

impl Feed {
    fn latest(&self, protocol: u8) -> Result<&'static Driver> {
        let mut best = None;
        for item in &self.0 {
            if item["draft"] == true || item["prerelease"] == true {
                continue;
            }
            ensure!(
                item["draft"] == false && item["prerelease"] == false,
                "Invalid driver release flags. Retry later."
            );
            let tag = item["tag_name"]
                .as_str()
                .context("Missing driver release tag. Retry later.")?;
            let Some(version) = tag.strip_prefix('v') else {
                continue;
            };
            let Some(driver) = RELEASES
                .drivers
                .iter()
                .find(|d| d.protocol == protocol && d.version == version)
            else {
                continue;
            };
            let number = stable(version)?;
            ensure!(
                best.as_ref().is_none_or(|(v, _, _)| number != *v),
                "Duplicate driver version. Retry later."
            );
            if best.as_ref().is_none_or(|(v, _, _)| number > *v) {
                best = Some((number, driver, item));
            }
        }
        let (_, driver, item) =
            best.context("No compatible pinned driver release found. Retry or update Kanata GUI.")?;
        let version = &driver.version;
        let name = format!("Karabiner-DriverKit-VirtualHIDDevice-{version}.pkg");
        let url = format!("https://github.com/{REPO}/releases/download/v{version}/{name}");
        let assets = item["assets"]
            .as_array()
            .context("Missing driver assets. Retry later.")?;
        let mut matches = assets.iter().filter(|asset| asset["name"] == name);
        let pkg = matches.next().context("No driver package. Retry later.")?;
        ensure!(
            matches.next().is_none()
                && pkg["state"] == "uploaded"
                && pkg["browser_download_url"] == url
                && pkg["digest"] == format!("sha256:{}", driver.sha),
            "Driver package does not match the catalog. Update Kanata GUI before installing."
        );
        Ok(driver)
    }
}

impl Manager {
    pub(super) fn driver_update_state(&self) -> Value {
        let check = &self.driver_updates;
        let mut state = json!({"installed":self.installed_driver,"checking":check.pending.is_some(),
            "checked":check.result.is_some(),"error":null,"available":null,"notice":""});
        if let Some(result) = &check.result {
            match result
                .as_ref()
                .map_err(ToString::to_string)
                .and_then(|feed| self.driver_offer(feed).map_err(|e| e.to_string()))
            {
                Ok(offer) => {
                    state["available"] = json!(offer);
                    if !self.ext || !self.vhid {
                        state["notice"] = json!("Check the driver helper and approve the extension in System Settings. Restart only if macOS requests it, then recheck before resuming.");
                    }
                }
                Err(message) => state["error"] = json!(message),
            }
        }
        state
    }
    pub(super) fn require_driver_offer(&self, version: &str) -> Result<()> {
        let feed = self
            .driver_updates
            .result
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .context("Check for driver updates again.")?;
        ensure!(
            self.driver_offer(feed)?.as_deref() == Some(version),
            "Driver offer changed. Check for updates again."
        );
        pair(&self.p.engine, version)?;
        Ok(())
    }
    fn driver_offer(&self, feed: &Feed) -> Result<Option<String>> {
        ensure!(
            !self.installed_driver.is_empty(),
            "Driver receipt missing or unreadable. Check setup in Kanata Components."
        );
        let current = stable(&self.installed_driver)?;
        let (e, _) = pair(&self.installed_engine, &self.installed_driver).context(
            "Unsupported installed engine or driver. Check Kanata Components or update Kanata GUI.",
        )?;
        ensure!(self.helper && self.matches(), "Check the control helper and select the installed components in Kanata Components before updating.");
        let target = feed.latest(e.protocol)?;
        let latest = stable(&target.version)?;
        ensure!(latest >= current,"Installed driver is newer than the compatible release feed. Retry later; do not downgrade.");
        Ok((latest > current).then(|| target.version.clone()))
    }
    pub(super) fn poll_driver(&mut self, start: bool, fetch: fn(Weak<()>) -> Result<Feed>) {
        let check = &mut self.driver_updates;
        if let Some(job) = check.pending.take() {
            if job.is_finished() {
                check.result =
                    Some(job.join().unwrap_or_else(|_| {
                        Err(anyhow::anyhow!("Driver check interrupted. Retry."))
                    }));
            } else {
                check.pending = Some(job);
            }
        } else if start {
            check.result = None;
            let lifetime = Arc::downgrade(&check.lifetime);
            match std::thread::Builder::new().spawn(move || fetch(lifetime)) {
                Ok(job) => check.pending = Some(job),
                Err(e) => check.result = Some(Err(e.into())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    impl Check {
        pub(crate) fn fixture(&mut self) {
            self.result = Some(Ok(Feed(vec![release("9.1.0")])));
        }
    }
    fn managed() -> Manager {
        let mut m = Manager {
            installed_driver: "9.0.0".into(),
            installed_engine: "1.13.0".into(),
            helper: true,
            ext: true,
            vhid: true,
            ..Default::default()
        };
        m.p.driver = m.installed_driver.clone();
        m
    }
    fn release(v: &str) -> Value {
        let name = format!("Karabiner-DriverKit-VirtualHIDDevice-{v}.pkg");
        let sha = &pair("1.13.0", v).unwrap().1.sha;
        json!({"tag_name":format!("v{v}"),"draft":false,"prerelease":false,"assets":[{"name":name,"state":"uploaded","digest":format!("sha256:{sha}"),"browser_download_url":format!("https://github.com/pqrs-org/Karabiner-DriverKit-VirtualHIDDevice/releases/download/v{v}/{name}")}]})
    }
    #[test]
    fn confirmation_is_required_and_bound_to_the_receipt() -> Result<()> {
        let mut m = managed();
        m.running = true;
        assert!(m.plan_change("planDriverUpdate", "9.1.0").is_err());
        m.driver_updates.fixture();
        assert!(m.plan_change("planDriverUpdate", "8.9.0").is_err());
        m.plan_change("planDriverUpdate", "9.1.0")?;
        let plan = m.pending_change.as_ref().unwrap();
        assert!(plan.setup && m.running);
        assert_eq!(plan.driver, "9.1.0");
        assert_eq!(plan.engine, m.installed_engine);
        assert_eq!(m.p.driver, "9.0.0");
        let token = plan.token.clone();
        m.driver_install = "changed".into();
        assert_ne!(
            token,
            m.change_token(&plan.engine, &plan.driver, plan.variant)
        );
        assert!(m.running && m.matches());
        m.driver_updates.result = Some(Err(anyhow::anyhow!("offline")));
        assert!(m.require_driver_offer("9.1.0").is_err());
        Ok(())
    }
    #[test]
    fn current_and_unsupported() -> Result<()> {
        let mut m = managed();
        let feed = Feed(vec![release("9.0.0")]);
        assert_eq!(m.driver_offer(&feed)?, None);
        assert!(stable("9.10.0")? > stable("9.9.0")?);
        for version in ["", "unknown", "9.1.0-beta", "10.0.0", "6.2.0"] {
            m.installed_driver = version.into();
            assert!(m.driver_offer(&feed).is_err());
        }
        m = managed();
        m.ext = false;
        m.driver_updates.result = Some(Ok(feed));
        assert!(m.driver_update_state()["notice"]
            .as_str()
            .unwrap()
            .contains("approve"));
        Ok(())
    }
    #[test]
    fn refuses_untrusted_assets_and_incompatible_releases() {
        let m = managed();
        for key in ["state", "digest", "browser_download_url", "name"] {
            let mut item = release("9.1.0");
            item["assets"][0][key] = json!("unexpected");
            assert!(m.driver_offer(&Feed(vec![item])).is_err());
        }
        for key in ["draft", "prerelease"] {
            let mut item = release("9.1.0");
            item[key] = json!(true);
            assert!(m.driver_offer(&Feed(vec![item])).is_err());
        }
        assert!(m.driver_offer(&Feed(vec![])).is_err());
        assert!(m.driver_offer(&Feed(vec![release("8.9.0")])).is_err());
        assert!(Feed(vec![release("9.1.0")]).latest(5).is_err());
    }
    #[test]
    #[ignore = "Read-only GitHub check against the pinned release"]
    fn official_feed() -> Result<()> {
        let owner = Arc::new(());
        let feed = fetch(Arc::downgrade(&owner))?;
        assert_eq!(managed().driver_offer(&feed)?.as_deref(), Some("9.1.0"));
        assert_eq!(feed.latest(5)?.version, "6.2.0");
        Ok(())
    }
    #[test]
    fn newer_offer_and_failure() {
        let mut m = managed();
        m.driver_updates.result = Some(Ok(Feed(vec![release("9.1.0"), release("9.0.0")])));
        assert_eq!(m.driver_update_state()["available"], "9.1.0");
        m.poll_driver(true, |_| anyhow::bail!("offline"));
        assert_eq!(m.driver_update_state()["checking"], true);
        assert!(m.driver_update_state()["available"].is_null());
        for _ in 0..100 {
            m.poll_driver(false, |_| unreachable!());
            if m.driver_updates.pending.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(m.driver_update_state()["error"], "offline");
    }
}
