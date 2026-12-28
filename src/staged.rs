use super::*;

#[derive(Serialize)]
pub(super) struct Candidate {
    version: String,
    driver: String,
    pub(super) variant: &'static str,
    valid: Option<bool>,
    output: String,
    config: String,
}

#[derive(Deserialize)]
struct Confirmation {
    version: String,
    driver: String,
    variant: String,
    approval: String,
}

pub(super) fn pinned_engine(
    selected: &updates::Release,
) -> Result<(&'static Engine, &updates::Asset)> {
    let version = &selected.version;
    let asset = selected
        .asset
        .as_ref()
        .context("No Apple Silicon download yet. Check the changelog for details.")?;
    let e = RELEASES
        .engines
        .iter()
        .find(|e| &e.tag == version && !e.tag.contains('-'))
        .context("This release is not pinned. Update Kanata GUI before downloading it.")?;
    ensure!(
        asset.name == "macos-binaries-arm64.zip" && asset.url == e.url(),
        "Wrong release or architecture. Check for updates again."
    );
    ensure!(
        asset.sha256.as_ref().is_none_or(|hash| hash == &e.archive),
        "GitHub SHA-256 differs from the catalog. Update Kanata GUI."
    );
    Ok((e, asset))
}

impl Manager {
    pub(super) fn install_kanata(&mut self, value: &str) -> Result<()> {
        let c: Confirmation =
            serde_json::from_str(value).context("Review the staged update again.")?;
        let s = self.verified_stage(&c.version)?;
        ensure!(
            c.driver == s.driver && c.variant == s.variant,
            "Staged components changed. Review the update again."
        );
        ensure!(
            self.helper && self.matches(),
            "Select the installed components in General before updating."
        );
        let offer = self
            .available_update()
            .filter(|r| r.version == c.version)
            .context("Check for updates and review the current offer again.")?;
        pinned_engine(offer)?;
        if self.p.cmd_allowed {
            ensure!(
                !self.running && !c.approval.is_empty(),
                "Pause and review your command profile first."
            );
            install::approved(&self.p, &c.approval)?;
            ensure!(
                fs::read_to_string(install::RECEIPT)? == c.approval,
                "Approve the changed profile in Kanata Components before updating."
            );
        } else {
            ensure!(c.approval.is_empty(), "Unexpected command authorization");
        }
        if !self.p.config.is_empty() {
            self.test_kanata(&c.version)?;
        }
        let mut target = self.p.clone();
        target.engine = c.version;
        target.driver = c.driver;
        let script = install::update_script(&self.dir, &self.p, &target, &c.approval)?;
        self.pause_for_setup()?;
        let result = install::admin(&script);
        self.status(true);
        result.context("Update did not finish. Check Kanata Components before resuming.")?;
        ensure!(
            self.matches_prefs(&target),
            "Could not confirm the new engine and driver. Check Kanata Components."
        );
        self.p.engine = target.engine;
        self.p.driver = target.driver;
        self.staged = None;
        self.valid = None;
        self.save()
            .context("Installed, but could not save the new selection. Check Kanata Components.")?;
        self.notice = format!(
            "Installed Kanata {}. Check driver and privacy permissions, then Resume.",
            self.p.engine
        );
        Ok(())
    }

    fn verified_stage(&mut self, version: &str) -> Result<&mut Candidate> {
        let stage = self
            .staged
            .as_ref()
            .filter(|s| s.version == version && s.variant == variant(self.p.cmd_allowed))
            .context("Download the selected Kanata release and variant first.")?;
        let (e, _) = pair(version, &stage.driver)?;
        let path = self.dir.join("update.new");
        if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
            || !install::sha(&path).is_ok_and(|hash| hash == e.hash(self.p.cmd_allowed))
        {
            self.staged = None;
            anyhow::bail!("Staged Kanata is missing or changed. Download it again.");
        }
        self.staged.as_mut().context("Download the update first.")
    }

    pub(super) fn test_kanata(&mut self, version: &str) -> Result<()> {
        let bin = self.dir.join("update.new");
        let prefs = self.p.clone();
        let dir = self
            .dir
            .join(format!("update-check-{}", std::process::id()));
        let path = Path::new(&prefs.config);
        let s = self.verified_stage(version)?;
        s.valid = None;
        s.output.clear();
        ensure!(
            path.is_absolute() && path.is_file(),
            "Select an existing configuration in General first."
        );
        // Never reuse the active engine's candidate.kbd for a preview.
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let result = stage(&bin, &dir, &prefs, false);
        fs::remove_dir(&dir)?;
        s.config = prefs.config;
        s.valid = Some(result.is_ok());
        if let Err(err) = result {
            s.output = format!("{err:#}").chars().take(4096).collect();
            anyhow::bail!("Kanata {version} rejected the selected configuration. Review the check output and retry.");
        }
        self.notice =
            format!("Kanata {version} accepted the selected configuration. Nothing installed.");
        Ok(())
    }
    pub(super) fn download_kanata(
        &mut self,
        value: &str,
        platform: (&str, &str),
        fetch: impl FnOnce(&str, &Path, &str) -> Result<()>,
    ) -> Result<()> {
        self.staged = None;
        ensure!(
            platform == ("macos", "aarch64"),
            "Kanata GUI updates require an Apple Silicon Mac."
        );
        let selected: updates::Release =
            serde_json::from_str(value).context("Select a Kanata release.")?;
        ensure!(
            self.available_update() == Some(&selected),
            "Offer changed. Check for updates again."
        );
        let (e, asset) = pinned_engine(&selected)?;
        let version = &selected.version;
        let mut draft = Self {
            p: self.p.clone(),
            ..Self::default()
        };
        draft.choose(version)?;
        let cmd = self.p.cmd_allowed;
        self.ensure_dir()?;
        let zip = self.dir.join(format!("{}.zip", e.archive));
        fetch(&e.url(), &zip, &e.archive)
            .context("Could not download Kanata. Check your connection and retry.")?;
        ensure!(
            fs::metadata(&zip)?.len() == asset.size,
            "Archive size differs from GitHub. Check for updates again."
        );
        install::write_engine(
            self.dir.join("update.new"),
            e,
            cmd,
            &install::unpack(&zip, cmd)?,
        )
        .context("Could not verify the staged executable. Download Kanata again.")?;
        self.notice = format!(
            "Verified Kanata {version} ({}). Nothing installed.",
            variant(cmd)
        );
        self.staged = Some(Candidate {
            version: selected.version,
            driver: draft.p.driver,
            variant: variant(cmd),
            valid: None,
            output: String::new(),
            config: String::new(),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires pinned 1.13.0 target/fixture/engine.zip; no services or elevation"]
    fn staged_check() -> Result<()> {
        let dir = std::env::current_dir()?.join(format!("target/staged-{}", std::process::id()));
        let mut m = Manager::load(dir.join("private"))?;
        m.ensure_dir()?;
        m.choose("1.12.0")?;
        m.running = true;
        m.valid = Some(true);
        let config = dir.join("selected config.kbd");
        m.p.config = config.display().to_string();
        m.save()?;
        let runtime = m.dir.join("runtime.kbd");
        fs::write(&runtime, b"unchanged")?;
        let settings = fs::read(m.dir.join("settings.json"))?;
        fs::copy(
            "target/fixture/engine.zip",
            m.dir.join(format!("{}.zip", recommended().archive)),
        )?;
        m.installed_engine = m.p.engine.clone();
        m.updates.fixture(release());
        m.dispatch("downloadKanata", &release().to_string())?;
        let state = m.state();
        assert_eq!(state["kanataStage"]["version"], "1.13.0");
        assert_eq!(state["kanataStage"]["driver"], "9.1.0");
        for (text, valid) in [
            ("(defsrc a) (deflayer base b)", true),
            ("(defsrc a) (deflayer base", false),
        ] {
            fs::write(&config, text)?;
            let result = m.dispatch("testKanata", "1.13.0");
            assert_eq!(result.is_ok(), valid, "{result:?}");
            let stage = &m.state()["kanataStage"];
            assert_eq!(stage["valid"], valid);
            if !valid {
                m.helper = true;
                m.installed_driver = m.p.driver.clone();
                let err = m.install_kanata(r#"{"version":"1.13.0","driver":"9.1.0","variant":"Standard","approval":""}"#).unwrap_err();
                assert!(err.to_string().contains("rejected"));
            }
            assert_eq!(stage["output"].as_str().unwrap().is_empty(), valid);
            assert!(!m.dir.join("candidate.kbd").exists());
            assert_eq!(fs::read_to_string(&config)?, text);
            assert_eq!(fs::read(&runtime)?, b"unchanged");
            assert_eq!(fs::read(m.dir.join("settings.json"))?, settings);
            assert!(m.running && !m.p.paused && m.valid == Some(true));
        }
        fs::write(&config, "(defsrc a) (deflayer base b)")?;
        m.p.overrides.insert("VirtualHID".into(), false);
        assert!(m.dispatch("testKanata", "1.13.0").is_err());
        assert_eq!(m.state()["kanataStage"]["valid"], false);
        assert_eq!(fs::read(&runtime)?, b"unchanged");
        m.p.overrides.clear();
        let selected = m.dir.join("candidate.kbd");
        fs::write(&selected, "(defsrc a) (deflayer base b)")?;
        m.p.config = selected.display().to_string();
        m.dispatch("testKanata", "1.13.0")?;
        assert_eq!(
            fs::read_to_string(&selected)?,
            "(defsrc a) (deflayer base b)"
        );
        fs::write(m.dir.join("update.new"), b"changed")?;
        assert!(m
            .dispatch("testKanata", "1.13.0")
            .unwrap_err()
            .to_string()
            .contains("Download"));
        assert!(
            m.state()["kanataStage"].is_null(),
            "changed binary is no longer ready"
        );
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn install_requires_download() -> Result<()> {
        let mut m = Manager::default();
        m.choose("1.12.0")?;
        let err = m
            .install_kanata(
                r#"{"version":"1.13.0","driver":"9.1.0","variant":"Standard","approval":""}"#,
            )
            .unwrap_err();
        assert!(err.to_string().contains("Download"), "{err}");
        assert_eq!(m.p.engine, "1.12.0");
        assert!(!m.p.paused);
        Ok(())
    }

    fn release() -> Value {
        json!({"version":"1.13.0", "changelog":"https://github.com/jtroo/kanata/releases/tag/v1.13.0", "asset":{
            "name":"macos-binaries-arm64.zip",
            "url":"https://github.com/jtroo/kanata/releases/download/v1.13.0/macos-binaries-arm64.zip",
            "size":2581067, "sha256":recommended().archive
        }})
    }

    #[test]
    fn selection_and_download_failure() -> Result<()> {
        let mut m = Manager::load(
            std::env::temp_dir().join(format!("kg-download-{}", std::process::id())),
        )?;
        m.choose("1.12.0")?;
        m.running = true;
        m.installed_engine = m.p.engine.clone();
        let mut selection = release();
        for platform in [("linux", "aarch64"), ("macos", "x86_64")] {
            assert!(m
                .download_kanata(&selection.to_string(), platform, |_, _, _| panic!())
                .unwrap_err()
                .to_string()
                .contains("Apple Silicon"));
        }
        for field in ["sha256", "name", "url"] {
            let mut bad = release();
            bad["asset"][field] = json!("wrong");
            m.updates.fixture(bad.clone());
            assert!(m
                .download_kanata(&bad.to_string(), ("macos", "aarch64"), |_, _, _| panic!())
                .is_err());
        }
        selection["asset"]["sha256"] = Value::Null;
        m.updates.fixture(selection.clone());
        let err = m
            .download_kanata(
                &selection.to_string(),
                ("macos", "aarch64"),
                |url, path, hash| {
                    assert_eq!(url, selection["asset"]["url"]);
                    assert_eq!(hash, recommended().archive);
                    assert!(path.starts_with(std::env::temp_dir()));
                    anyhow::bail!("offline")
                },
            )
            .unwrap_err();
        assert!(format!("{err:#}").contains("offline"));
        assert!(m.running && m.state()["kanataStage"].is_null());
        assert_eq!(m.p.engine, "1.12.0");
        fs::remove_dir(m.dir)?;
        Ok(())
    }
}
