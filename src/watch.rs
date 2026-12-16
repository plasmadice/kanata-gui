use super::*;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
#[derive(Default)]
pub struct Monitor(Option<Vec<u64>>);
impl Monitor {
    pub fn changed(&mut self, mut entries: Vec<u64>, active: bool, wake: bool) -> bool {
        entries.sort_unstable();
        let changed = self
            .0
            .replace(entries)
            .is_some_and(|old| Some(&old) != self.0.as_ref());
        active && (wake || changed)
    }
}
pub fn physical(name: &str) -> bool {
    let s = name.to_lowercase();
    !s.is_empty()
        && !["virtualhid", "virtual keyboard", "kanata virtual"]
            .iter()
            .any(|k| s.contains(k))
}
pub fn hid(text: &str) -> Result<(Vec<u64>, BTreeSet<String>)> {
    let mut ids = vec![];
    let mut names = BTreeSet::new();
    for line in text.lines().filter(|s| !s.trim().is_empty()) {
        let obj: serde_json::Value = serde_json::from_str(line)?;
        if obj["type"] != "device" {
            continue;
        }
        if let Some(name) = obj["Product"].as_str().filter(|s| physical(s)) {
            names.insert(name.to_owned());
            ids.push(
                obj["IORegistryEntryID"]
                    .as_u64()
                    .context("Missing device ID")?,
            );
        }
    }
    Ok((ids, names))
}
pub struct Resolved {
    pub source: String,
    pub files: Vec<PathBuf>,
}
// Only rewrite top-level include path tokens in a transient runtime copy.
// Validity and include semantics otherwise belong to the native engine.
pub fn resolve(text: &str, config: &Path) -> Result<Resolved> {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut depth = 0usize;
    let mut head = false;
    let mut include = false;
    let mut source = String::new();
    let mut files = vec![];
    let mut last = 0;
    while i < bytes.len() {
        let tail = &text[i..];
        if tail.starts_with(";;") {
            i += tail.find('\n').unwrap_or(tail.len());
            continue;
        }
        if tail.starts_with("#|") {
            i += tail.find("|#").context("Unterminated comment")? + 2;
            continue;
        }
        match bytes[i] {
            b'(' => {
                depth += 1;
                head = depth == 1;
                include = false;
                i += 1;
                continue;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                head = false;
                include = false;
                i += 1;
                continue;
            }
            x if x.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            _ => {}
        }
        let start = i;
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() {
                let c = bytes[i];
                i += 1;
                if c == b'"' {
                    break;
                }
                if c == b'\\' && i < bytes.len() {
                    i += 1
                }
            }
        } else {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && !b"()".contains(&bytes[i]) {
                i += 1
            }
        }
        let token = &text[start..i];
        if include {
            let path = Path::new(token.trim_matches('"'));
            let full = config
                .parent()
                .context("Expected absolute config path")?
                .join(path);
            if !path.is_absolute() {
                let name = full.to_str().context("Invalid include path")?;
                ensure!(
                    !name.contains(['"', '\n', '\r']),
                    "Unsupported include path"
                );
                source.push_str(&text[last..start]);
                source.push('"');
                source.push_str(name);
                source.push('"');
                last = i;
            }
            files.push(full);
        }
        include = head && token == "include";
        head = false;
    }
    source.push_str(&text[last..]);
    Ok(Resolved { source, files })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_resolution() {
        let path = Path::new("/test/A B/user.kbd");
        let s=";; (include commented)\r\n#| (include skipped) |#\r\n(include \"keys here.kbd\")\r\n(include foo)\n(defsrc a)";
        let t = resolve(s, path).unwrap();
        assert_eq!(
            t.files,
            vec![
                PathBuf::from("/test/A B/keys here.kbd"),
                PathBuf::from("/test/A B/foo")
            ]
        );
        assert_eq!(
            t.source,
            s.replace("keys here.kbd", "/test/A B/keys here.kbd")
                .replace("include foo", "include \"/test/A B/foo\"")
        );
    }
    #[test]
    fn reconnect() {
        let mut w = Monitor::default();
        let ids = vec![1, 2];
        assert!(!w.changed(ids.clone(), true, false));
        assert!(!w.changed(vec![2, 1], true, false));
        assert!(w.changed(vec![1, 3], true, false));
        assert!(!w.changed(vec![1], false, true));
        assert!(!w.changed(vec![1], true, false));
        assert!(w.changed(vec![1], true, true));
    }
    #[test]
    fn duplicates() {
        let a = r#"{"type":"device","Product":"USB","IORegistryEntryID":2}
{"type":"service","Product":"USB","IORegistryEntryID":7}
{"type":"device","Product":"USB","IORegistryEntryID":1}
{"type":"device","Product":"Karabiner DriverKit VirtualHIDKeyboard 1.8.0","IORegistryEntryID":9}"#;
        let (ids, names) = hid(a).unwrap();
        assert_eq!(ids.len(), 2);
        assert_eq!(names.len(), 1);
        assert!(hid("not json").is_err());
    }
}
