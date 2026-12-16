"""Exercise the real controller protocol against a throwaway GUI sleep job. Never root."""
from pathlib import Path
import os, subprocess, tempfile, plistlib, uuid, shutil

base = Path(__file__).resolve().parents[1]
assert os.getuid() >= 501
label = 'dev.kanata-gui.fixture.' + uuid.uuid4().hex
domain = 'gui/' + str(os.getuid())
job = domain + '/' + label

def launch(*args):
    return subprocess.run(['/bin/launchctl', *args], capture_output=True)

with tempfile.TemporaryDirectory(dir=base / 'target') as work:
    root = Path(work)
    plist = root / 'fixture.plist'
    plist.write_bytes(plistlib.dumps(dict(Label=label, ProgramArguments=['/bin/sleep', '60'], RunAtLoad=False, KeepAlive=False, ThrottleInterval=1)))
    (root/'src').mkdir()
    shutil.copy(base/'Cargo.lock',root/'Cargo.lock')
    manifest = (base/'Cargo.toml').read_text().replace('[lib]\ncrate-type = ["staticlib", "rlib"]\n','')
    (root/'Cargo.toml').write_text(manifest)
    src = (base/'src/bin/kg-control.rs').read_text()
    assert 'system/dev.kanata-gui.engine' in src
    code = src.replace('system/dev.kanata-gui.engine',job)
    (root/'src/main.rs').write_text(code + r"""
#[test] fn lifecycle() {
    for (verb,expect) in [(b'?',b'0'),(b's',b'1'),(b'p',b'0'),(b's',b'1'),(b'r',b'1'),(b'p',b'0')] {
        let (a,mut b)=UnixStream::pair().unwrap();b.write_all(&[verb]).unwrap();
        handle(a,unsafe{libc::getuid()},dispatch).unwrap();let mut result=[0]; b.read_exact(&mut result).unwrap();
        println!("{} -> {}",verb as char,result[0] as char);assert_eq!(result[0],expect);
    }
}
""")
    launch('bootstrap',domain,str(plist)).check_returncode()
    try:
        subprocess.run(['cargo','test','--locked','--offline','lifecycle','--','--nocapture'],cwd=root,check=True)
    finally:
        launch('bootout',job).check_returncode()
        assert launch('print',job).returncode != 0
        print('Verified disposable job removal')
