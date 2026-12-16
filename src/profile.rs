use anyhow::{ensure, Context, Result};
use std::{collections::BTreeMap, ops::Range};

const INCLUDE: &str = "macos-dev-names-include";
const EXCLUDE: &str = "macos-dev-names-exclude";

fn safe_name(name: &str) -> bool {
    // Both DriverKit versions interpret even unprefixed hex strings as hashes.
    let hex = name
        .strip_prefix("0x")
        .or_else(|| name.strip_prefix("0X"))
        .unwrap_or(name);
    !name.is_empty()
        && name == name.trim()
        && !name.contains(['"', '\\'])
        && !name.contains(char::is_control)
        && u64::from_str_radix(hex, 16).is_err()
}

fn explicit_hash(name: &str) -> Option<u64> {
    let digits = name
        .strip_prefix("0x")
        .or_else(|| name.strip_prefix("0X"))?;
    if !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(digits, 16).ok()
}
pub fn excluded_hashes(source: &str) -> Vec<u64> {
    parse(source)
        .map(|f| f.names.iter().filter_map(|n| explicit_hash(n)).collect())
        .unwrap_or_default()
}

fn virtual_device(name: &str) -> bool {
    let lower = name.to_lowercase();
    ["karabiner", "sidecar", "virtual"]
        .iter()
        .any(|s| lower.contains(s))
}

#[derive(serde::Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NativeDevice {
    pub hash: String,
    pub vendor: String,
    pub product: String,
    pub name: String,
    pub virtual_device: bool,
}

pub fn table(text: &str) -> Vec<NativeDevice> {
    text.lines()
        .take_while(|l| !l.trim_start().starts_with("Configuration example:"))
        .filter_map(|line| {
            let (hash, rest) = line.trim_start().split_once(char::is_whitespace)?;
            u64::from_str_radix(hash.strip_prefix("0x")?, 16).ok()?;
            let (vendor, rest) = rest.trim_start().split_once(char::is_whitespace)?;
            let (product, name) = rest.trim_start().split_once(char::is_whitespace)?;
            vendor.parse::<u32>().ok()?;
            product.parse::<u32>().ok()?;
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            Some(NativeDevice {
                hash: hash.into(),
                vendor: vendor.into(),
                product: product.into(),
                name: name.into(),
                virtual_device: virtual_device(name),
            })
        })
        .collect()
}

pub fn physical_names(devices: &[NativeDevice]) -> Vec<String> {
    let mut names = Vec::new();
    for d in devices {
        if !d.virtual_device && safe_name(&d.name) && !names.contains(&d.name) {
            names.push(d.name.clone());
        }
    }
    names
}

pub fn save_render(source: &str, overrides: &BTreeMap<String, bool>) -> Result<String> {
    let filter = parse(source)?;
    let range = filter.value.context("No explicit macOS exclusion list")?;
    ensure!(
        !filter.include && source[range.clone()].starts_with('('),
        "Only a literal macOS exclusion list can be saved"
    );
    ensure!(
        !filter.indirect && source.matches(EXCLUDE).count() == 1,
        "Conditional or included configuration"
    );
    // Hash atoms are opaque: only accept explicitly quoted ones and never rewrite them.
    for atom in items(source, range.start + 1..range.end - 1)? {
        let value = &source[atom];
        ensure!(
            explicit_hash(unquote(value)).is_none() || value.starts_with('"'),
            "Unquoted hash"
        );
    }
    let edited = render(source, overrides)?;
    ensure!(
        edited.starts_with(&source[..range.start])
            && edited.ends_with(&source[range.end..])
            && edited != source,
        "No isolated change"
    );
    let check = parse(&edited)?;
    ensure!(
        excluded_hashes(source) == excluded_hashes(&edited)
            && !check.include
            && overrides.iter().all(|(k, v)| check.names.contains(k) != *v),
        "Unexpected device selection"
    );
    Ok(edited)
}

// Kanata's sexpr lexer recognizes comments only at token boundaries. A lone ';' is a key.
fn items(source: &str, range: Range<usize>) -> Result<Vec<Range<usize>>> {
    let mut result = Vec::new();
    let mut depth = 0;
    let mut start = range.start;
    let mut i = range.start;
    while i < range.end {
        let rest = &source[i..range.end];
        let end = |prefix: usize, delimiter: &str| {
            rest[prefix..]
                .find(delimiter)
                .map(|n| prefix + n + delimiter.len())
                .context("Unterminated Kanata comment or string")
        };
        if depth == 0 {
            start = i;
        }
        match rest.as_bytes()[0] {
            b if b.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b';' if rest.starts_with(";;") => {
                i += rest.find('\n').unwrap_or(rest.len());
                continue;
            }
            b'#' if rest.starts_with("#|") => {
                i += end(2, "|#")?;
                continue;
            }
            b'r' if rest.starts_with("r#\"") => i += end(3, "\"#")?,
            b'"' => {
                let len = end(1, "\"")?;
                ensure!(!rest[..len].contains('\n'), "Unterminated Kanata string");
                i += len;
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                ensure!(depth > 0, "Unexpected ')' in Kanata profile");
                depth -= 1;
                i += 1;
            }
            _ => {
                let len = rest
                    .find(|c: char| c.is_ascii_whitespace() || matches!(c, '(' | ')' | '"'))
                    .unwrap_or(rest.len());
                ensure!(
                    depth <= 1 || &rest[..len] != "defcfg",
                    "Nested defcfg cannot be overridden"
                );
                i += len;
            }
        }
        if depth == 0 {
            result.push(start..i);
        }
    }
    ensure!(depth == 0, "Unclosed Kanata list");
    Ok(result)
}

fn unquote(atom: &str) -> &str {
    if atom.starts_with("r#\"") {
        &atom[3..atom.len() - 2]
    } else if atom.starts_with('"') {
        &atom[1..atom.len() - 1]
    } else {
        atom
    }
}

fn device_names(source: &str, value: Range<usize>) -> Result<Vec<String>> {
    let text = &source[value.clone()];
    if text.starts_with('(') {
        return items(source, value.start + 1..value.end - 1)?
            .into_iter()
            .map(|part| {
                let atom = &source[part];
                ensure!(
                    !atom.starts_with(['(', '$']) && !matches!(atom, "t!" | "template-expand"),
                    "Expected a literal device name"
                );
                Ok(unquote(atom).to_owned())
            })
            .collect();
    }
    // Only scalar syntax splits at colons, with \: denoting a literal colon.
    ensure!(
        !text.starts_with('$'),
        "Expected literal macOS device names"
    );
    let mut names = vec![];
    let mut name = String::new();
    let mut parts = unquote(text).split(':').peekable();
    while let Some(part) = parts.next() {
        if part.ends_with('\\') && parts.peek().is_some() {
            name.push_str(part.trim_end_matches('\\'));
            name.push(':');
        } else {
            name.push_str(part);
            names.push(std::mem::take(&mut name));
        }
    }
    Ok(names)
}

#[derive(Default)]
struct Filter {
    indirect: bool,
    include: bool,
    names: Vec<String>,
    value: Option<Range<usize>>,
    close: Option<usize>,
}

fn parse(source: &str) -> Result<Filter> {
    let mut filter = Filter::default();
    let bom = source.len() - source.strip_prefix('\u{feff}').unwrap_or(source).len();
    for form in items(source, bom..source.len())? {
        ensure!(
            source[form.clone()].starts_with('('),
            "Expected a top-level Kanata list"
        );
        let parts = items(source, form.start + 1..form.end - 1)?;
        let Some((head, options)) = parts.split_first() else {
            continue;
        };
        if matches!(
            &source[head.clone()],
            "include" | "platform" | "environment"
        ) {
            filter.indirect = true;
        }
        if &source[head.clone()] != "defcfg" {
            continue;
        }
        ensure!(filter.close.is_none(), "Multiple defcfg blocks");
        filter.close = Some(form.end - 1);
        for pair in options.chunks(2) {
            let key = &source[pair[0].clone()];
            let value = pair.get(1).context("Missing defcfg value")?.clone();
            ensure!(!key.starts_with('('), "Expected a literal defcfg option");
            if matches!(key, INCLUDE | EXCLUDE) {
                ensure!(filter.value.is_none(), "Use only one macOS device filter");
                filter.include = key == INCLUDE;
                filter.names = device_names(source, value.clone())?;
                ensure!(
                    filter.names.iter().all(|n| (safe_name(n)
                        && !(filter.include && virtual_device(n)))
                        || (!filter.include
                            && source[value.clone()].starts_with('(')
                            && explicit_hash(n).is_some())),
                    "Unsupported macOS device name or hash in defcfg"
                );
                filter.value = Some(value);
            } else if source[value.clone()].starts_with('(') {
                // A template in a value position can expand to additional key/value pairs.
                let parts = items(source, value.start + 1..value.end - 1)?;
                ensure!(
                    !parts
                        .first()
                        .is_some_and(|p| matches!(&source[p.clone()], "t!" | "template-expand")),
                    "Cannot override a templated defcfg"
                );
            }
        }
    }
    Ok(filter)
}

pub fn names(source: &str) -> Result<Vec<String>> {
    let mut names = parse(source)?.names;
    names.retain(|n| !virtual_device(n) && safe_name(n));
    Ok(names)
}

pub fn enabled(source: &str, name: &str) -> Result<bool> {
    ensure!(safe_name(name), "Unsupported or unsafe macOS device name");
    let filter = parse(source)?;
    Ok(!virtual_device(name) && filter.include == filter.names.iter().any(|n| n == name))
}

pub fn render(source: &str, overrides: &BTreeMap<String, bool>) -> Result<String> {
    if overrides.is_empty() {
        return Ok(source.to_owned());
    }
    let filter = parse(source)?;
    let mut result = source.to_owned();
    let mut add = Vec::new();
    for (name, &on) in overrides {
        ensure!(
            safe_name(name) && !virtual_device(name),
            "Unsupported or unsafe macOS device name"
        );
        if on == filter.include && !filter.names.contains(name) {
            add.push(format!("\"{name}\""));
        }
    }
    let keep = |name: &String| overrides.get(name).is_none_or(|&on| on == filter.include);
    if let Some(value) = filter.value {
        if source[value.clone()].starts_with('(') {
            // Edit individual atoms so comments and other spelling survive.
            let atoms = items(source, value.start + 1..value.end - 1)?;
            if !add.is_empty() {
                result.insert_str(value.end - 1, &format!(" {}", add.join(" ")));
            }
            for (atom, name) in atoms.into_iter().zip(&filter.names).rev() {
                if !keep(name) {
                    result.replace_range(atom, " ");
                }
            }
        } else if !add.is_empty() || !filter.names.iter().all(keep) {
            let names = filter
                .names
                .iter()
                .filter(|n| keep(n))
                .map(|n| format!("\"{n}\""))
                .chain(add)
                .collect::<Vec<_>>();
            result.replace_range(value, &format!("({})", names.join(" ")));
        }
    } else if !add.is_empty() {
        let option = format!("{EXCLUDE} ({})", add.join(" "));
        if let Some(close) = filter.close {
            result.insert_str(close, &format!("\n  {option}\n"));
        } else {
            result.push_str(&format!("\n(defcfg {option})\n"));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_existing_virtual_exclusions_but_never_offers_them() {
        let source = r#"(defcfg macos-dev-names-exclude ("Karabiner VirtualHIDKeyboard" Planck))"#;
        let result = render(source, &BTreeMap::from([("Planck".into(), true)])).unwrap();
        assert!(result.contains("Karabiner VirtualHIDKeyboard"));
        assert!(names(&result).unwrap().is_empty());
        assert!(!enabled("(defcfg)", "Sidecar Keyboard").unwrap());
        assert!(enabled("(defcfg)", "\0").is_err());
    }

    #[test]
    fn rejects_ambiguous_filters_and_broken_syntax() {
        let changes = BTreeMap::from([("Planck".into(), false)]);
        for source in [
            "(defcfg process-unmapped-keys (t! opts))",
            "(defcfg)(defcfg)",
            "(defcfg process-unmapped-keys)",
            "(defcfg macos-dev-names-include () macos-dev-names-exclude ())",
            "(defcfg macos-dev-names-include () macos-dev-names-include ())",
            "(platform (macos) (defcfg))",
            "(defcfg macos-dev-names-include $names)",
            "(defcfg macos-dev-names-include (t! keyboards))",
            "(defcfg macos-dev-names-include ((Nested)))",
            "(defcfg macos-dev-names-include (\"0x12345678\"))",
            "(defcfg macos-dev-names-include (\"Sidecar Keyboard\"))",
            "(defcfg macos-dev-names-exclude \"\")",
            "(defcfg macos-dev-names-include r#\"A\"B\"#)",
            "(defcfg",
            ")",
            "(defsrc \"unfinished)",
            "#| unfinished",
            "(defvar var r#\"unterminated)",
        ] {
            assert!(render(source, &changes).is_err(), "{source}");
        }
    }

    #[test]
    fn rejects_unsafe_or_virtual_override_keys() {
        for name in [
            "",
            " ",
            "USB\nBoard",
            "USB\0Board",
            " X",
            "\\",
            "\") (evil)",
            "0xDEAD",
            "Karabiner",
            "VirtualHID",
            "SideCAR",
        ] {
            assert!(
                render("(defcfg)", &BTreeMap::from([(name.into(), true)])).is_err(),
                "{name}"
            );
        }
    }

    #[test]
    fn defaults_to_exclusion_and_keeps_unrelated_devices_enabled() {
        let changes = BTreeMap::from([("Planck".into(), true), ("Office Keyboard".into(), false)]);
        for source in [
            "\u{feff}(defsrc a) ;; end",
            "(defcfg process-unmapped-keys yes)",
            "(defcfg macos-dev-names-exclude Planck)",
        ] {
            let result = render(source, &changes).unwrap();
            assert_eq!(names(&result).unwrap(), ["Office Keyboard"]);
            assert!(enabled(&result, "Planck").unwrap());
            assert!(enabled(&result, "Other").unwrap());
            assert!(!enabled(&result, "Office Keyboard").unwrap());
            assert_eq!(result.matches("(defcfg").count(), 1);
            if source.starts_with('\u{feff}') {
                assert!(result.starts_with(source));
            }
        }
    }

    #[test]
    fn updates_allowlist_without_opening_it_or_losing_comments() {
        let source = "(include \"local.kbd\")\n(defcfg process-unmapped-keys yes\n  macos-dev-names-include (Planck ;; keep this\n  \"US board\" Planck))\n(defsrc a)";
        let overrides = BTreeMap::from([("Planck".into(), false), ("New ;; (ISO)".into(), true)]);
        let result = render(source, &overrides).unwrap();
        assert!(result.starts_with(source.split("(Planck").next().unwrap()));
        assert!(result.contains(";; keep this\n"));
        assert!(result.ends_with("))\n(defsrc a)"));
        assert_eq!(names(&result).unwrap(), ["US board", "New ;; (ISO)"]);
        assert!(!enabled(&result, "Other").unwrap());
        assert_eq!(render(&result, &overrides).unwrap(), result);
        let empty = render(
            "(defcfg macos-dev-names-include Planck)",
            &BTreeMap::from([("Planck".into(), false)]),
        )
        .unwrap();
        assert!(!enabled(&empty, "Other").unwrap());
        assert!(!enabled(&empty, "Planck").unwrap());
    }

    #[test]
    fn finds_only_real_filters_and_handles_both_native_value_forms() {
        let source = r##";; (defcfg macos-dev-names-include (Wrong))
            #| ) (defcfg) |# (include "parts (1).kbd")
            (defvar text r#"(defcfg) "
                ;; )"#)
            (defcfg linux-dev ("foo()" "bar")
                macos-dev-names-include ("Über (ISO)" #| ) |# Planck "USB:Keyboard"))
            (defsrc ; a)"##;
        assert_eq!(
            names(source).unwrap(),
            ["Über (ISO)", "Planck", "USB:Keyboard"]
        );
        assert!(enabled(source, "Planck").unwrap());
        assert!(!enabled(source, "planck").unwrap());
        let deny = r#"(defcfg macos-dev-names-exclude "USB\:Keyboard:Planck")"#;
        assert_eq!(names(deny).unwrap(), ["USB:Keyboard", "Planck"]);
        assert!(!enabled(deny, "USB:Keyboard").unwrap());
        assert!(enabled(deny, "Another").unwrap());
        assert!(enabled("(defsrc a)", "Another").unwrap());
    }

    #[test]
    fn preserves_unparsed_source_on_reset() {
        let source = "\u{feff}(include \"relative.kbd\")\r\n#| unfinished";
        assert_eq!(render(source, &BTreeMap::new()).unwrap(), source);
    }

    #[test]
    fn reads_only_physical_named_list_rows_once() {
        let listing = "Available keyboard devices:\n\
            hash                 vendor_id  product_id product_key\n\
            0xA816D7EB39EF        1452       834        Apple Internal Keyboard / Trackpad\n\
            0xFE                 1          2          Planck (rev 6)\n\
            0xFF                 2          3          Planck (rev 6)\n\
            0x21                 2          3          Karabiner DriverKit VirtualHIDKeyboard\n\
            0x22                 2          3          Sidecar Keyboard\n\
            0x23                 2          3          Virtual HID Keyboard\n\
            0x24                 2          3          \n\
            0x25                 2          3          bad\"name\n\
            0x26                 2          XX         not a row\n\
            0x27                 2          3          0xABCD\n\
            Configuration example:\n  (defcfg macos-dev-names-include (\"Hidden\"))";
        assert_eq!(
            physical_names(&table(listing)),
            ["Apple Internal Keyboard / Trackpad", "Planck (rev 6)"]
        );
    }
}
