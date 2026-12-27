"""Run the privileged update body as a regular user against disposable files only."""
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile

base = Path(__file__).resolve().parents[1]
assert os.getuid() != 0
script = (base / 'macos/update.sh').read_text()
fixture = r'''
set -eu
root=$PWD/live; stage=$PWD/stage; jobs=$PWD/jobs; managed=yes
labels='dev.kanata-gui.engine dev.kanata-gui.control'; id=fixture
existing=6.2.0; oldversion=6.2.0; version=9.0.0; phash=''; engine=$PWD/new; pkg=$PWD/new.pkg; oldpkg=$PWD/old.pkg
fail(){ printf '%s\n' "$1" >&2; exit 1; }
safe(){ [ -f "$1" ] && [ ! -L "$1" ] || fail unsafe; }
verify(){ safe "$1"; [ "$(shasum -a 256 "$1" | cut -d ' ' -f 1)" = "$2" ] || fail checksum; }
plutil(){ printf %s "$root/runtime.kbd"; }
pgrep(){ return 1; }
install(){ if [ "$1" = -o ]; then shift 4; fi; command install "$@"; }
mv(){ if [ "$fault" = replace ] && [ "$2" = "$stage/kanata" ]; then echo refused >&2; return 1; fi; command mv "$@"; }
loaded(){ [ -e "$jobs/$1" ]; }
stop_jobs(){ for l in $labels; do rm -f "$jobs/$l"; done; }
launchctl(){
 [ "$1" = bootstrap ] || fail unexpected
 if [ "$fault" = bootstrap ] && [ "$(cat "$root/driver")" = 9.0.0 ]; then echo refused >&2; return 1; fi
 touch "${3%.plist}"
}
installer(){
 cp "$2" receipt
 if [ "$fault" = driver ] && [ "$2" = "$stage/driver.pkg" ]; then echo refused >&2; return 1; fi
}
pkgutil(){ if [ "$1" = --check-signature ]; then echo 'Developer ID Installer: test (G43BCU2T37)'; else echo "version: $(cat receipt)"; fi; }
spctl(){ :; }
check_vendor(){ :; }
'''
for fault in ['replace', 'driver', 'bootstrap', 'none']:
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        for name in ['live', 'stage', 'jobs']:
            (work / name).mkdir()
        for label in ['dev.kanata-gui.engine', 'dev.kanata-gui.control']:
            for suffix in ['', '.plist']:
                (work / 'jobs' / (label + suffix)).touch()
        files = {'live/kanata': b'old', 'new': b'new', 'old.pkg': b'6.2.0', 'new.pkg': b'9.0.0',
                 'live/driver': b'6.2.0', 'receipt': b'6.2.0'}
        for name, data in files.items():
            (work / name).write_bytes(data)
        env = dict(fault=fault, PATH='/usr/bin:/bin:/usr/sbin:/sbin')
        for key, name in [('oldhash', 'live/kanata'), ('ehash', 'new'), ('dhash', 'new.pkg'), ('oldhash_driver', 'old.pkg')]:
            env[key] = hashlib.sha256(files[name]).hexdigest()
        original_inode = (work / 'live/kanata').stat().st_ino
        result = subprocess.run(['/bin/sh', '-c', fixture + script], cwd=work, env=env, capture_output=True)
        ok = fault == 'none'
        assert (result.returncode == 0) == ok, result.stderr
        assert ok or b'refused' in result.stderr, result.stderr
        assert ok or (work / 'live/kanata').stat().st_ino == original_inode
        assert (work / 'live/kanata').read_bytes() == (b'new' if ok else b'old')
        assert (work / 'live/driver').read_bytes() == (work / 'receipt').read_bytes() == (b'9.0.0' if ok else b'6.2.0')
        assert all((work / 'jobs' / ('dev.kanata-gui.' + label)).exists() for label in ['engine', 'control'])
        print(f'PASS: {fault} — engine, receipt and jobs verified')
