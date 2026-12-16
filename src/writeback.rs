//! Explicit opt-in only. Never write through a symlink or edit an included file.
use super::*;
use sha2::{Digest, Sha256};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

fn acceptable(path: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    ensure!(
        m.is_file()
            && m.nlink() == 1
            && m.uid() == unsafe { libc::getuid() }
            && m.mode() & 0o7022 == 0
            && m.mode() & 0o200 != 0,
        "Save requires a writable, unshared regular file owned by you"
    );
    Ok(m)
}
pub fn token(p: &Prefs, src: &str) -> String {
    if p.overrides.is_empty()
        || acceptable(Path::new(&p.config)).is_err()
        || profile::save_render(src, &p.overrides).is_err()
    {
        return String::new();
    }
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&(&p.config, &p.overrides)).unwrap());
    hash.update(src);
    format!("{:x}", hash.finalize())
}
fn swap(a: &Path, b: &Path) -> Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(a.as_os_str().as_bytes())?;
    let b = CString::new(b.as_os_str().as_bytes())?;
    // A single APFS operation makes the old file the backup; never unlink the original.
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
pub fn commit(
    p: &Prefs,
    confirmed: &str,
    validate: impl FnOnce(&Path) -> Result<()>,
) -> Result<PathBuf> {
    let path = Path::new(&p.config);
    let original = acceptable(path)?;
    let src = fs::read_to_string(path)?;
    ensure!(
        !confirmed.is_empty() && token(p, &src) == confirmed,
        "Config or selection changed. Refresh and review before saving."
    );
    let rendered = profile::save_render(&src, &p.overrides)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let backup = path.with_file_name(format!(
        "{}.kanata-gui-{now}.bak",
        path.file_name()
            .context("Missing filename")?
            .to_string_lossy()
    ));
    let mut staged = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&backup)?;
    let staged_id = staged.metadata()?.ino();
    let result = (|| -> Result<()> {
        staged.write_all(rendered.as_bytes())?;
        staged.sync_all()?;
        validate(&backup)?;
        let current = acceptable(path)?;
        ensure!(
            current.ino() == original.ino()
                && current.mode() == original.mode()
                && fs::read_to_string(path)? == src,
            "File changed during validation"
        );
        ensure!(
            acceptable(&backup)?.ino() == staged_id && fs::read_to_string(&backup)? == rendered,
            "Staging file changed"
        );
        staged.set_permissions(fs::Permissions::from_mode(original.mode() & 0o777))?;
        swap(path, &backup)
    })();
    if result.is_err() && fs::symlink_metadata(&backup).is_ok_and(|m| m.ino() == staged_id) {
        let _ = fs::remove_file(&backup);
    }
    result?;
    ensure!(
        fs::read_to_string(&backup)? == src && fs::read_to_string(path)? == rendered,
        "File changed during save. Inspect {}",
        backup.display()
    );
    Ok(backup)
}
