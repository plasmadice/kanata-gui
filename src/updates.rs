use super::*;
use semver::Version;
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct Check {
    result: Option<Result<Releases>>,
    pending: Option<std::thread::JoinHandle<Result<Releases>>>,
    started: Option<Instant>,
    lifetime: Arc<()>,
}

#[derive(Default)]
pub(super) struct Releases {
    stable: Option<Release>,
    prereleases: Vec<(Version, Release)>,
}

#[derive(Serialize, Deserialize, PartialEq)]
pub(super) struct Release {
    pub(super) version: String,
    pub(super) changelog: String,
    pub(super) asset: Option<Asset>,
}

#[derive(Serialize, Deserialize, PartialEq)]
pub(super) struct Asset {
    pub(super) name: String,
    pub(super) url: String,
    pub(super) size: u64,
    pub(super) sha256: Option<String>,
}

impl Check {
    #[cfg(test)]
    pub(super) fn fixture(&mut self, value: Value) {
        self.result = Some(Ok(Releases {
            stable: Some(serde_json::from_value(value).unwrap()),
            ..Default::default()
        }));
    }
    fn poll(&mut self, force: bool, fetch: fn(Weak<()>) -> Result<Releases>) {
        if let Some(job) = self.pending.take() {
            if job.is_finished() {
                self.result = Some(
                    job.join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("Kanata check interrupted"))),
                );
            } else {
                self.pending = Some(job);
            }
            return;
        }
        let interval = if matches!(self.result, Some(Err(_))) {
            15 * 60
        } else {
            6 * 3600
        };
        if !force
            && self
                .started
                .is_some_and(|t| t.elapsed() < Duration::from_secs(interval))
        {
            return;
        }
        self.started = Some(Instant::now());
        let lifetime = Arc::downgrade(&self.lifetime);
        match std::thread::Builder::new().spawn(move || fetch(lifetime)) {
            Ok(job) => {
                self.pending = Some(job);
                self.result = None;
            }
            Err(e) => self.result = Some(Err(e.into())),
        }
    }
}

pub(super) fn fetch(lifetime: Weak<()>) -> Result<Releases> {
    let mut releases = Vec::new();
    for page in 1..=10 {
        // Dropping the check detaches the worker; don't request another page.
        ensure!(lifetime.upgrade().is_some(), "Kanata check cancelled");
        let url =
            format!("https://api.github.com/repos/jtroo/kanata/releases?per_page=100&page={page}");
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
        .context("Could not check Kanata releases on GitHub. Check your connection and retry.")?;
        let batch: Vec<Value> =
            serde_json::from_str(&data).context("Invalid GitHub release response")?;
        let done = batch.len() < 100;
        releases.extend(batch);
        if done {
            return latest(&releases);
        }
    }
    anyhow::bail!("GitHub release list exceeded the check limit")
}

const SOURCE: &str = "https://github.com/jtroo/kanata/releases";
const ARCHIVE: &str = "macos-binaries-arm64.zip";

fn version(tag: &str) -> Result<Version, semver::Error> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag))
}

fn latest(releases: &[Value]) -> Result<Releases> {
    let mut candidates: Vec<_> = releases
        .iter()
        .filter(|r| r["draft"] == false)
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?;
            let v = version(tag).ok()?;
            let preview = r["prerelease"].as_bool()? || !v.pre.is_empty();
            Some((v, tag, r, preview))
        })
        .collect();
    ensure!(
        !candidates.is_empty() || releases.iter().all(|r| r["draft"] == true),
        "No valid Kanata release metadata found"
    );
    candidates.sort_by(|a, b| b.0.cmp_precedence(&a.0));
    let mut found = Releases::default();
    for (v, tag, r, preview) in candidates {
        if preview {
            // A broken preview must not suppress the stable offer.
            let Ok(release) = parse_release(&v, tag, r) else {
                continue;
            };
            if release.asset.is_some() {
                found.prereleases.push((v, release));
            }
        } else if found.stable.is_none() {
            found.stable = Some(parse_release(&v, tag, r)?);
        }
    }
    found
        .prereleases
        .dedup_by(|a, b| a.0.cmp_precedence(&b.0).is_eq());
    Ok(found)
}

fn parse_release(v: &Version, tag: &str, release: &Value) -> Result<Release> {
    let asset = release["assets"]
        .as_array()
        .context("Missing Kanata assets")?
        .iter()
        .find(|a| a["name"] == ARCHIVE)
        .map(|a| archive(a, tag))
        .transpose()?;
    Ok(Release {
        version: v.to_string(),
        changelog: format!("{SOURCE}/tag/{tag}"),
        asset,
    })
}

fn archive(a: &Value, tag: &str) -> Result<Asset> {
    let url = format!("{SOURCE}/download/{tag}/{ARCHIVE}");
    ensure!(
        a["browser_download_url"] == url,
        "Unexpected Kanata asset URL"
    );
    let size = a["size"]
        .as_u64()
        .filter(|n| *n > 0)
        .context("Invalid Kanata archive size")?;
    let sha256 = if a["digest"].is_null() {
        None
    } else {
        let hash = a["digest"]
            .as_str()
            .and_then(|d| d.strip_prefix("sha256:"))
            .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .context("Invalid Kanata archive digest")?;
        Some(hash.to_ascii_lowercase())
    };
    Ok(Asset {
        name: ARCHIVE.into(),
        url,
        size,
        sha256,
    })
}

impl Manager {
    pub(super) fn poll_updates(&mut self, action: &str, fetch: fn(Weak<()>) -> Result<Releases>) {
        let manual = action == "checkKanataUpdate";
        // A tick may collect a manual result even when it cannot start a check.
        let poll = matches!(action, "tick" | "onboarding")
            && (self.p.update_checks || self.updates.pending.is_some());
        if (manual || poll) && !self.installed_engine.is_empty() {
            self.updates.poll(manual, fetch);
        }
    }

    pub(super) fn available_update(&self) -> Option<&Release> {
        let releases = self.updates.result.as_ref()?.as_ref().ok()?;
        let release = releases.stable.as_ref()?;
        version(&release.version)
            .ok()?
            .cmp_precedence(&version(&self.installed_engine).ok()?)
            .is_gt()
            .then_some(release)
    }

    pub(super) fn update_state(&self) -> Value {
        let result = self.updates.result.as_ref();
        let latest = self.available_update();
        let installed = version(&self.installed_engine);
        let prereleases: Vec<_> = match (result, &installed) {
            (Some(Ok(releases)), Ok(current)) => releases
                .prereleases
                .iter()
                .take_while(|(v, _)| v.cmp_precedence(current).is_gt())
                .map(|(_, r)| r)
                .collect(),
            _ => Vec::new(),
        };
        let (status, error) = match result {
            _ if self.installed_engine.is_empty() && self.identity.is_none() => {
                ("notInstalled", String::new())
            }
            _ if installed.is_err() => ("failed", "Unknown installed Kanata version".into()),
            None if self.updates.pending.is_some() => ("checking", String::new()),
            None if !self.p.update_checks => ("disabled", String::new()),
            None => ("unchecked", String::new()),
            Some(Err(e)) => ("failed", e.to_string()),
            Some(Ok(_)) if latest.is_some() => ("available", String::new()),
            Some(Ok(_)) => ("upToDate", String::new()),
        };
        let download_error = latest
            .and_then(|r| staged::pinned_engine(r).err())
            .map(|e| e.to_string());
        json!({"enabled": self.p.update_checks, "installed": self.installed_engine, "status": status, "latest": latest,
               "prereleases": prereleases, "error": error, "downloadError": download_error})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stable() -> Value {
        json!({"tag_name":"v1.13.0", "draft":false, "prerelease":false,
        "html_url":"https://github.com/jtroo/kanata/releases/tag/v1.13.0",
        "assets":[{"name":"macos-binaries-x64.zip"}, {
            "name":"macos-binaries-arm64.zip", "size":2581067,
            "browser_download_url":"https://github.com/jtroo/kanata/releases/download/v1.13.0/macos-binaries-arm64.zip",
            "digest":"sha256:8bbf344c05708d2df5d3eb06d9a03758b92e56b97afeb24c3622da8870039407"
        }]})
    }

    fn preview(tag: &str) -> Value {
        let mut r = stable();
        r["tag_name"] = json!(tag);
        r["prerelease"] = json!(true);
        r["assets"][1]["browser_download_url"] =
            json!(format!("{SOURCE}/download/{tag}/{ARCHIVE}"));
        r
    }

    #[test]
    fn prerelease_only_is_not_an_offer() {
        let mut m = Manager {
            installed_engine: "1.12.0".into(),
            ..Manager::default()
        };
        m.updates.result = Some(latest(&[preview("v1.13.0-prerelease-1")]));
        let snapshot = m.state();
        let state = &snapshot["kanataUpdate"];
        assert_eq!(state["status"], "upToDate");
        assert!(state["latest"].is_null() && state["downloadError"].is_null());
        assert!(m.available_update().is_none());
        assert_eq!(snapshot["recommended"], recommended().tag);
        assert_eq!(state["prereleases"][0]["version"], "1.13.0-prerelease-1");
        assert_eq!(
            state["prereleases"][0]["changelog"],
            format!("{SOURCE}/tag/v1.13.0-prerelease-1")
        );
    }

    #[test]
    fn stable_offer() {
        let mut m = Manager {
            installed_engine: "1.12.0".into(),
            ..Manager::default()
        };
        m.updates.result = Some(latest(&[stable()]));
        let state = &m.state()["kanataUpdate"];
        assert_eq!(state["latest"]["version"], "1.13.0");
        assert_eq!(state["status"], "available");
        assert!(state["downloadError"].is_null());
        assert_eq!(state["prereleases"], json!([]));
        assert_eq!(state["latest"]["changelog"], stable()["html_url"]);
        let asset = &state["latest"]["asset"];
        assert_eq!(asset["name"], "macos-binaries-arm64.zip");
        assert_eq!(asset["url"], stable()["assets"][1]["browser_download_url"]);
        assert_eq!(asset["size"], 2581067);
        assert_eq!(
            format!("sha256:{}", asset["sha256"].as_str().unwrap()),
            stable()["assets"][1]["digest"]
        );
    }

    #[test]
    fn unpinned_release_still_announces_without_offering_install() {
        let mut m = Manager {
            installed_engine: "1.12.0".into(),
            ..Manager::default()
        };
        let mut newer = stable();
        newer["tag_name"] = json!("v1.14.0");
        newer["assets"][1]["browser_download_url"] =
            json!(format!("{SOURCE}/download/v1.14.0/{ARCHIVE}"));
        m.updates.result = Some(latest(&[newer]));
        let state = m.update_state();
        assert_eq!(state["status"], "available");
        assert!(state["downloadError"]
            .as_str()
            .is_some_and(|e| e.contains("Update Kanata GUI")));
    }

    #[test]
    fn mixed_releases_keep_the_stable_offer_and_sort_compatible_previews() {
        let mut m = Manager {
            installed_engine: "1.12.0".into(),
            ..Manager::default()
        };
        let mut invalid = preview("v1.17.0-alpha");
        invalid["assets"][1]["digest"] = json!("invalid");
        let mut suffix = preview("v1.16.0-rc.2");
        suffix["prerelease"] = json!(false);
        m.updates.result = Some(latest(&[
            preview("v1.14.0"),
            json!({"tag_name":"v1.15.0", "draft":true, "prerelease":false, "assets":[]}),
            suffix,
            preview("1.16.0-rc.10"),
            preview("v1.16.0-rc.10+build"),
            invalid,
            json!({"tag_name":"v1.18.0", "draft":false, "prerelease":true,
                   "assets":[{"name":"macos-binaries-x64.zip"}]}),
            stable(),
            json!({"tag_name":"1.9.0", "draft":false, "prerelease":false, "assets":[]}),
        ]));
        let state = m.update_state();
        assert_eq!(state["status"], "available");
        assert_eq!(state["latest"]["version"], "1.13.0");
        assert!(state["downloadError"].is_null());
        let versions: Vec<_> = state["prereleases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["version"].as_str().unwrap())
            .collect();
        assert_eq!(versions, ["1.16.0-rc.10", "1.16.0-rc.2", "1.14.0"]);
    }

    #[test]
    fn installed_preview_excludes_older_and_equal_builds_but_not_the_final() {
        let mut m = Manager {
            installed_engine: "v1.13.0-rc.2+local".into(),
            ..Manager::default()
        };
        let mut draft = preview("v2.0.0-rc.1");
        draft["draft"] = json!(true);
        m.updates.result = Some(latest(&[
            stable(),
            draft,
            preview("v1.13.0-rc.1"),
            preview("v1.13.0-rc.2"),
            preview("v1.13.0-rc.3"),
        ]));
        let state = m.update_state();
        assert_eq!(state["status"], "available");
        assert_eq!(state["latest"]["version"], "1.13.0");
        assert_eq!(state["prereleases"].as_array().unwrap().len(), 1);
        assert_eq!(state["prereleases"][0]["version"], "1.13.0-rc.3");
        m.installed_engine = "1.13.0".into();
        let current = m.update_state();
        assert_eq!(current["status"], "upToDate");
        assert!(current["latest"].is_null());
        assert_eq!(current["prereleases"], json!([]));
    }

    #[test]
    fn compares_installed_release_on_each_snapshot() {
        let mut m = Manager::default();
        m.updates.result = Some(latest(&[stable()]));
        for (installed, status) in [
            ("", "notInstalled"),
            ("1.9.0", "available"),
            ("1.13.0-prerelease-1", "available"),
            ("1.13.0", "upToDate"),
            ("v1.13.0+local", "upToDate"),
            ("1.14.0", "upToDate"),
            ("broken", "failed"),
        ] {
            m.installed_engine = installed.into();
            assert_eq!(m.update_state()["status"], status, "{installed}");
            assert_eq!(m.available_update().is_some(), status == "available");
        }
    }

    #[test]
    fn empty_feed_is_current_but_missing_release_flags_are_not() {
        let mut m = Manager {
            installed_engine: "1.12.0".into(),
            ..Manager::default()
        };
        m.updates.result = Some(latest(&[]));
        let state = m.update_state();
        assert_eq!(state["status"], "upToDate");
        assert!(state["latest"].is_null());
        assert_eq!(state["prereleases"], json!([]));
        for field in ["draft", "prerelease"] {
            let mut invalid = stable();
            invalid[field] = Value::Null;
            m.updates.result = Some(latest(&[invalid]));
            assert_eq!(m.update_state()["status"], "failed");
        }
    }

    #[test]
    fn failed_check_is_not_current() {
        let mut m = Manager {
            installed_engine: "1.12.0".into(),
            ..Manager::default()
        };
        for field in ["browser_download_url", "digest", "size"] {
            let mut invalid = stable();
            invalid["assets"][1][field] = json!("unexpected");
            m.updates.result = Some(latest(&[invalid]));
            let state = m.update_state();
            assert_eq!(state["status"], "failed");
            assert!(!state["error"].as_str().unwrap().is_empty());
            assert!(state["latest"].is_null() && m.available_update().is_none());
        }
    }

    #[test]
    fn update_checks_gate_startup_and_runtime() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("kg-poll-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let mut m = Manager::load(dir.clone())?;
        m.installed_engine = "1.12.0".into();
        m.poll_updates("tick", |_| latest(&[stable()]));
        assert_eq!(m.update_state()["status"], "checking");
        let lifetime = Arc::downgrade(&m.updates.lifetime);
        m.dispatch("updateChecks", "false")?;
        assert!(m.updates.pending.is_none());
        assert!(lifetime.upgrade().is_none());
        m = Manager::load(dir.clone())?;
        m.installed_engine = "1.12.0".into();
        for action in ["tick", "tick", "onboarding"] {
            m.poll_updates(action, |_| panic!("checks disabled"));
            assert!(m.updates.started.is_none());
            assert_eq!(m.update_state()["status"], "disabled");
        }
        m.poll_updates("checkKanataUpdate", |_| latest(&[stable()]));
        assert_eq!(m.update_state()["status"], "checking");
        let deadline = Instant::now() + Duration::from_secs(3);
        while m.updates.pending.is_some() {
            assert!(Instant::now() < deadline);
            m.poll_updates("tick", |_| panic!("duplicate manual check"));
        }
        assert_eq!(m.update_state()["status"], "available");
        assert_eq!(m.update_state()["enabled"], false);
        m.updates.started = Some(Instant::now() - Duration::from_secs(7 * 3600));
        m.poll_updates("tick", |_| panic!("automatic checks disabled"));
        assert!(m.updates.pending.is_none());
        m.dispatch("updateChecks", "true")?;
        m.poll_updates("tick", |_| latest(&[stable(), preview("v1.14.0-rc.1")]));
        assert_eq!(m.update_state()["status"], "checking");
        let started = Instant::now();
        while m.update_state()["status"] == "checking" {
            assert!(started.elapsed() < Duration::from_secs(3));
            std::thread::yield_now();
            m.poll_updates("tick", |_| panic!("duplicate check"));
        }
        assert!(m.available_update().is_some());
        assert_eq!(m.update_state()["prereleases"][0]["version"], "1.14.0-rc.1");
        m.dispatch("updateChecks", "false")?;
        assert_eq!(m.update_state()["prereleases"], json!([]));
        assert!(m.available_update().is_none() && m.update_state()["latest"].is_null());
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn background_check_is_cached_and_retryable() {
        let mut m = Manager {
            installed_engine: "1.12.0".into(),
            ..Manager::default()
        };
        m.updates.poll(false, |_| latest(&[stable()]));
        assert_eq!(m.update_state()["status"], "checking");
        for expected in ["available", "failed"] {
            let started = Instant::now();
            while m.update_state()["status"] == "checking" {
                assert!(started.elapsed() < Duration::from_secs(3));
                std::thread::yield_now();
                m.updates.poll(false, |_| panic!("duplicate check"));
            }
            m.updates.poll(false, |_| panic!("uncached check"));
            assert_eq!(m.update_state()["status"], expected);
            if expected == "available" {
                m.updates.poll(true, |_| anyhow::bail!("offline"));
            }
        }
        assert_eq!(m.update_state()["error"], "offline");
        assert!(m.available_update().is_none());
    }

    #[test]
    fn unknown_binary_is_not_a_verified_install() {
        let m = Manager {
            identity: Some((42, 1)),
            ..Manager::default()
        };
        assert_eq!(m.update_state()["status"], "failed");
        assert!(m.available_update().is_none());
    }

    #[test]
    fn no_fallback_to_another_architecture() {
        let mut release = stable();
        release["assets"].as_array_mut().unwrap().pop();
        let selected = latest(&[release]).unwrap().stable.unwrap();
        assert_eq!(selected.version, "1.13.0");
        assert!(selected.asset.is_none());
    }

    #[test]
    fn installed_not_selected() {
        let mut m = Manager {
            installed_engine: "1.12.0".into(),
            ..Manager::default()
        };
        m.choose("1.13.0-prerelease-1").unwrap();
        let state = &m.state()["kanataUpdate"];
        assert_eq!(state["installed"], "1.12.0");
        assert_eq!(state["status"], "unchecked");
    }
}
