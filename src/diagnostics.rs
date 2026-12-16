use super::*;
use std::{
    collections::VecDeque,
    io::{Seek, SeekFrom},
    time::{SystemTime, UNIX_EPOCH},
};
const LOG: &str = "/Library/KanataGUI/engine.log";
pub fn registration(label: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>Label</key><string>{label}</string><key>RunAtLoad</key><true/><key>KeepAlive</key><false/><key>ProgramArguments</key><array><string>{BIN}</string><string>--macos-request-permissions</string></array></dict></plist>"#
    )
}
// Ask the engine itself, in a separate Aqua job, so its TCC identity isn't the manager's.
pub fn register(dir: &Path) -> Result<()> {
    ensure!(
        installed().is_some(),
        "Verify the installed engine before requesting access."
    );
    if !output(BIN, &["--help"])?.contains("--macos-request-permissions") {
        anyhow::bail!("This release requires manual registration.")
    }
    let domain = format!("gui/{}", unsafe { libc::getuid() });
    let label = format!("dev.kanata-gui.request.{}", std::process::id());
    let target = format!("{domain}/{label}");
    let plist = dir.join(format!("{label}.plist"));
    atomic(&plist, registration(&label).as_bytes())?;
    let boot = output(
        "/bin/launchctl",
        &[
            "bootstrap",
            &domain,
            plist.to_str().context("Invalid path")?,
        ],
    );
    let _ = fs::remove_file(&plist);
    boot?;
    let mut ok = false;
    for _ in 0..32 {
        std::thread::sleep(Duration::from_millis(150));
        if let Ok(info) = output("/bin/launchctl", &["print", &target]) {
            if let Some(exit) = info
                .lines()
                .find_map(|s| s.trim().strip_prefix("last exit code = "))
            {
                if exit != "(never exited)" {
                    ok = exit == "0";
                    break;
                }
            }
        }
    }
    output("/bin/launchctl", &["bootout", &target])?;
    ensure!(ok, "Automatic permission request did not complete.");
    Ok(())
}
pub fn tcc(text: &str) -> String {
    let mut result = BTreeMap::new();
    for line in text
        .lines()
        .filter(|l| l.contains("euid=0,") && l.contains("binary_path=/Library/KanataGUI/kanata}"))
    {
        let grant = if line.contains("kTCCServiceAccessibility") {
            "Accessibility"
        } else if line.contains("kTCCServiceListenEvent") {
            "Input Monitoring"
        } else {
            continue;
        };
        let status = if line.contains("Auth Right: Allowed") {
            "allowed"
        } else if line.contains("Auth Right: Denied") || line.contains("Auth Right: Unknown") {
            "not granted at launch"
        } else {
            continue;
        };
        result.insert(grant, status);
    }
    result
        .into_iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join(" · ")
}
fn last_access() -> String {
    let predicate = r#"process == "tccd" AND eventMessage CONTAINS[c] "KanataGUI/kanata" AND eventMessage CONTAINS "Handling access request""#;
    output(
        "/usr/bin/log",
        &[
            "show",
            "--style",
            "compact",
            "--last",
            "30s",
            "--info",
            "--predicate",
            predicate,
        ],
    )
    .map(|s| tcc(&s))
    .unwrap_or_default()
}
fn job(label: &str) -> String {
    let Ok(text) = output(
        "/bin/launchctl",
        &["print", &format!("system/dev.kanata-gui.{label}")],
    ) else {
        return format!("{label}: not loaded or unavailable");
    };
    let mut fields = vec![];
    for key in [
        "state",
        "pid",
        "runs",
        "last exit code",
        "last terminating signal",
    ] {
        if let Some(v) = text
            .lines()
            .map(str::trim)
            .find(|l| l.starts_with(&format!("{key} = ")))
        {
            fields.push(v.to_string())
        }
    }
    format!("{label}: {}", fields.join(" · "))
}
fn tail(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let n = file.metadata()?.len();
    file.seek(SeekFrom::Start(n.saturating_sub(24576)))?;
    let mut buf = Vec::new();
    file.take(24576).read_to_end(&mut buf)?;
    let mut lines = VecDeque::new();
    let text = String::from_utf8_lossy(&buf);
    for line in text.lines() {
        let mut escape = false;
        let s: String = line
            .chars()
            .filter(|c| {
                if *c == '\x1b' {
                    escape = true
                }
                if escape {
                    if c.is_ascii_alphabetic() {
                        escape = false
                    }
                    return false;
                }
                !c.is_control()
            })
            .take(600)
            .collect();
        if s.is_empty() {
            continue;
        }
        if lines.len() >= 100 {
            lines.pop_front();
        }
        lines.push_back(s);
    }
    Ok(lines.into_iter().collect::<Vec<_>>().join("\n"))
}
pub fn capture() -> bool {
    Path::new(LOG).is_file()
        && fs::read_to_string("/Library/LaunchDaemons/dev.kanata-gui.engine.plist")
            .is_ok_and(|s| s.contains(LOG))
}
impl Manager {
    pub(super) fn record(&mut self, event: &str) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            % 86400;
        if self.history.len() >= 200 {
            self.history.pop_front();
        }
        self.history.push_back(format!(
            "{:02}:{:02}:{:02} UTC  {}",
            now / 3600,
            (now / 60) % 60,
            now % 60,
            event.chars().take(750).collect::<String>()
        ));
    }
    pub(super) fn report(&mut self) {
        let mut info = ["engine", "control", "vhid", "activate"]
            .map(job)
            .join("\n");
        if capture() {
            let text =
                tail(Path::new(LOG)).unwrap_or_else(|e| format!("Cannot read engine log: {e}"));
            info.push_str("\n\nKanata errors · latest output\n");
            info.push_str(if text.is_empty() {
                "No errors recorded."
            } else {
                &text
            });
        } else {
            info.push_str("\n\nThis installation does not retain native engine output. Manager events and launchd results are available below.");
        }
        self.report = info;
    }
    pub(super) fn startup_error(&mut self, err: anyhow::Error) -> anyhow::Error {
        self.report();
        let summary = job("engine");
        self.record(&summary);
        let grants = last_access();
        if !grants.is_empty() {
            self.record(&grants)
        }
        let reason = self.startup_reason(&summary, &grants);
        self.record(&format!("Controller: {err}"));
        anyhow::anyhow!("{reason}")
    }
    pub(super) fn startup_reason(&mut self, summary: &str, grants: &str) -> &'static str {
        self.access_action = "access";
        if grants.contains("Accessibility: not granted") {
            "Kanata needs Accessibility. Enable the engine itself, then choose Resume."
        } else if grants.contains("Input Monitoring: not granted") {
            self.access_action = "input";
            "Enable Input Monitoring for the Kanata engine, then choose Resume."
        } else if summary
            .split(" · ")
            .any(|field| field.ends_with("last exit code = 1"))
        {
            "Kanata exited with code 1. Check Logs and the engine’s permissions."
        } else {
            self.access_action = "";
            "Kanata could not start. See Logs for the launchd result."
        }
    }
}
