//! Intentionally tiny. This process cannot install software, choose a profile,
//! run a caller-supplied command or accept arbitrary launchd labels.
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::{
        fs::{MetadataExt, PermissionsExt},
        io::AsRawFd,
        net::{UnixListener, UnixStream},
    },
    process::Command,
    thread,
    time::Duration,
};
const TARGET: &str = "system/dev.kanata-gui.engine";
const SOCKET: &str = "/Library/KanataGUI/control.sock";
fn args(action: u8) -> io::Result<&'static [&'static str]> {
    match action {
        b'?' => Ok(&["print", TARGET]),
        b'p' => Ok(&["kill", "SIGTERM", TARGET]),
        b's' => Ok(&["kickstart", TARGET]),
        b'r' => Ok(&["kickstart", "-k", TARGET]),
        _ => Err(io::Error::from(io::ErrorKind::InvalidInput)),
    }
}
fn running(text: &str) -> bool {
    text.lines().find_map(|l| l.trim().strip_prefix("state = ")) == Some("running")
}
fn call(action: u8) -> io::Result<Vec<u8>> {
    let out = Command::new("/bin/launchctl")
        .env_clear()
        .args(args(action)?)
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other("job unavailable"));
    }
    Ok(out.stdout)
}
fn dispatch(action: u8) -> io::Result<u8> {
    let status = || call(b'?').map(|o| running(&String::from_utf8_lossy(&o)));
    let was = status()?;
    if action == b'?' || (action == b's' && was) || (action == b'p' && !was) {
        return Ok(if was { b'1' } else { b'0' });
    }
    call(action)?;
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(100));
        if status()? == (action != b'p') {
            return Ok(if action == b'p' { b'0' } else { b'1' });
        }
    }
    Err(io::Error::other("unexpected service state"))
}
fn handle(
    mut peer: UnixStream,
    owner: u32,
    run: impl FnOnce(u8) -> io::Result<u8>,
) -> io::Result<()> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: the borrowed stream is live; both result slots are valid.
    if unsafe { libc::getpeereid(peer.as_raw_fd(), &mut uid, &mut gid) } != 0 || uid != owner {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    peer.set_read_timeout(Some(Duration::from_millis(700)))?;
    peer.set_write_timeout(Some(Duration::from_millis(700)))?;
    let mut buf = [0];
    peer.read_exact(&mut buf)?;
    args(buf[0])?;
    peer.write_all(&[run(buf[0]).unwrap_or(b'E')])
}
fn main() -> io::Result<()> {
    let owner = std::env::args()
        .nth(1)
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|n| *n >= 501)
        .ok_or(io::ErrorKind::InvalidInput)?;
    let dir = fs::symlink_metadata("/Library/KanataGUI")?;
    if unsafe { libc::geteuid() } != 0 || !dir.is_dir() || dir.uid() != 0 || dir.mode() & 0o022 != 0
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    unsafe { libc::umask(0o177) };
    if let Err(e) = fs::remove_file(SOCKET) {
        if e.kind() != io::ErrorKind::NotFound {
            return Err(e);
        }
    }
    let server = UnixListener::bind(SOCKET)?;
    fs::set_permissions(SOCKET, fs::Permissions::from_mode(0o600))?;
    std::os::unix::fs::chown(SOCKET, Some(owner), None)?;
    for conn in server.incoming() {
        let _ = handle(conn?, owner, dispatch);
    }
    Ok(())
}
#[test]
fn peer_gate() {
    let uid = unsafe { libc::getuid() };
    for (identity, verb, ok) in [
        (uid, b'p', true),
        (uid, b'r', true),
        (uid + 1, b'p', false),
        (uid, b'!', false),
    ] {
        let (a, mut b) = UnixStream::pair().unwrap();
        b.write_all(&[verb]).unwrap();
        assert_eq!(
            handle(a, identity, |x| {
                assert!(ok);
                Ok(x)
            })
            .is_ok(),
            ok
        );
        if ok {
            let mut reply = [0];
            b.read_exact(&mut reply).unwrap();
            assert_eq!(reply[0], verb)
        }
    }
}
#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn verbs_are_closed_and_labels_cannot_be_supplied() {
        for b in 0..=255 {
            assert_eq!(args(b).is_ok(), b"?psr".contains(&b));
        }
        for b in b"?psr" {
            assert_eq!(
                *args(*b).unwrap().last().unwrap(),
                "system/dev.kanata-gui.engine"
            );
        }
        assert_eq!(args(b'p').unwrap()[1], "SIGTERM");
    }
    #[test]
    fn distinguish_substates() {
        assert!(!running("\tstate = not running\n\t\tstate = running"));
        assert!(running("\tstate = running\n\tpid = 123"));
    }
}
