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
    for name in ['Cargo.toml','releases.json']:shutil.copy(base/name,root/name)
    shutil.copytree(base/'macos',root/'macos')
    for file in (base/'src').glob('*.rs'):shutil.copy(file,root/'src'/file.name)
    ctl = (base/'src/bin/kg-control.rs').read_text().replace('system/dev.kanata-gui.engine',job).replace('fn dispatch(action:', 'pub fn dispatch(action:')
    (root/'src/fixture_ctl.rs').write_text(ctl)
    src=(root/'src/lib.rs').read_text(); i=src.index('fn control(verb:');j=src.index('fn output(',i)
    src=src[:i]+"#[allow(dead_code)] mod fixture_ctl; fn control(verb:u8)->Result<bool>{Ok(fixture_ctl::dispatch(verb)? == b'1')}\n"+src[j:]
    assert 'control.sock' not in src and 'system/dev.kanata-gui.engine' not in ctl
    (root/'src/lib.rs').write_text(src+r"""
#[test] fn user_notice() -> Result<()> {
 let dir=std::env::current_dir()?.join("state");fs::create_dir(&dir)?;
 let f=dir.join("layout.kbd");let src="(defcfg macos-dev-names-exclude (\"Absent Board\"))\n(defsrc a)\n(deflayer base b)\n";fs::write(&f,src)?;
 let mut m=Manager::load(dir)?;m.p.config=f.display().to_string();m.p.watch=false;
 m.choose("1.12.0")?;
 m.dispatch("refresh","")?;assert!(!m.running);
 m.dispatch("resume","")?;assert!(m.running);assert_eq!(m.notice,"Kanata is running.");
 let extra=m.dir.parent().unwrap().join("alternative.kbd");fs::write(&extra,src)?;
 assert!(m.dispatch("select",extra.to_str().unwrap()).is_err());
 assert_eq!(m.p.config,f.display().to_string());assert!(control(b'?')?);
 let blocked=m.dispatch("input","").unwrap_err();assert!(blocked.to_string().contains("Pause Kanata"));println!("guard: {blocked}");
 for a in ["device","resetDevices"]{m.dispatch(a,"Absent Board")?;assert!(m.running);println!("{a}: {}",m.state()["notice"]);assert_eq!(m.notice,"Kanata restarted successfully with the new settings.");}
 m.dispatch("autoStart","true")?;
 let settings=m.dir.join("settings.json");let before=fs::read(&settings)?;
 m.dispatch("engine","1.12.0")?;
 assert!(m.pending_change.is_none() && m.running);
 for (action,v,tag,d,kind) in [("engine","1.13.0-prerelease-1","1.13.0-prerelease-1","9.1.0","Standard"),
     ("driver","8.9.0","1.13.0","8.9.0","Standard"),
     ("variant","cmd_allowed","1.12.0","6.2.0","cmd_allowed")] {
    m.dispatch(action,v)?;
    let c=m.pending_change.as_ref().unwrap();
    assert_eq!((c.engine.as_str(),c.driver.as_str(),c.variant),(tag,d,kind));
    assert!(m.running && control(b'?')? && m.p.engine=="1.12.0" && !m.p.cmd_allowed);
    assert_eq!(fs::read(&settings)?,before);
 }
 assert!(m.dispatch("applyComponents","outdated").is_err() && control(b'?')?);
 m.dispatch("variant","cmd_allowed")?;
 let token=m.pending_change.as_ref().unwrap().token.clone();
 m.dispatch("applyComponents",&token)?;
 assert!(m.p.cmd_allowed && !m.running && !m.wanted && !control(b'?')?);
 assert!(m.dispatch("applyComponents",&token).is_err());
 let mut after=Manager::load(m.dir.clone())?;
 assert!(after.p.paused && !after.p.should_start());
 after.dispatch("wake","")?;assert!(!control(b'?')?);
 after.dispatch("variant","Standard")?;
 let next=after.pending_change.as_ref().unwrap().token.clone();
 after.dispatch("applyComponents",&next)?;
 assert!(!after.p.cmd_allowed && after.p.paused);
 after.dispatch("resume","")?;m=after;
 println!("PASS: picker previews, no-op, stale confirmation, pause before review, pause on wake");
 for bits in [0,128,128|16,128|32,128|16|2,128|32|8,128|16|3,128|32|12,128|64,128|17|36] {
    assert!(!m.pause_if_disabled(bits)?);assert!(m.running);
 }
 for grant in ["input","access","off"] {
    if grant=="off" {assert!(m.pause_if_disabled(128|32|8|512)?);} else {m.dispatch("permissionLoss",grant)?;}
    assert!(!m.running && !m.wanted && m.p.paused && !control(b'?')?);
    println!("{grant}: {}",m.notice);assert!(m.notice.contains("Resume"));
    m.dispatch("autoStart","true")?;
    m.dispatch("watch","true")?;m.dispatch("wake","")?;assert!(!m.running);
    let mut fresh=Manager::load(m.dir.clone())?;fresh.dispatch("tick","")?;assert!(!fresh.running && !fresh.p.should_start());
    fresh.dispatch("onboarding","")?;assert!(!fresh.running && !fresh.p.should_start());
    fresh.dispatch("stopForQuit","")?;
    assert!(!Manager::load(fresh.dir.clone())?.p.should_start() && !fresh.p.lost_grant.is_empty());
    for action in ["recheck", "confirmPrivacy"] { assert!(fresh.dispatch(action,"").is_err()); }
    fresh.dispatch("resume","")?;assert!(fresh.running);m=fresh;
 }
 let before=fs::read(m.dir.join("settings.json"))?;
 m.dispatch("stopForQuit","")?;
 assert!(!m.running && !m.wanted && !control(b'?')?);
 assert_eq!(before,fs::read(m.dir.join("settings.json"))?);
 let mut reopened=Manager::load(m.dir.clone())?;
 reopened.dispatch("tick","")?;assert!(reopened.running && control(b'?')?);
 reopened.dispatch("pause","")?;reopened.dispatch("stopForQuit","")?;
 let mut paused=Manager::load(m.dir.clone())?;paused.dispatch("tick","")?;
 assert!(!paused.running && paused.p.paused && !control(b'?')?);
 println!("PASS: stop on quit, auto start on reopen and explicit pause preserved");
 let path=extra.to_str().unwrap();
 let bad=paused.dir.parent().unwrap().join("bad.kbd");fs::write(&bad,[0xff])?;
 assert!(paused.dispatch("select", bad.to_str().unwrap()).is_err());
 assert_eq!(Manager::load(paused.dir.clone())?.p.config, f.display().to_string());
 assert_eq!(paused.p.config, f.display().to_string());
 paused.p.overrides.insert("temporary".into(),true);
 paused.dispatch("select",path)?;let mut switched=Manager::load(paused.dir.clone())?;
 assert!(switched.p.paused && switched.p.overrides.is_empty() && !control(b'?')?);
 assert_eq!(switched.p.config,path);
 switched.dispatch("check","")?;switched.dispatch("resume","")?;
 assert!(switched.running);switched.dispatch("pause","")?;
 assert_eq!(fs::read_to_string(extra)?,src);assert_eq!(fs::read_to_string(f)?,src);
 println!("PASS: blocked live switch, unreadable config, paused switch, recheck and resume");
 // Exercise a confirmed driver plan with the disposable controller only.
 // An unpackaged build must refuse setup before any download or elevation.
 assert!(option_env!("KG_CONTROL_SHA").is_none());
 let mut updater=Manager::load(std::env::current_dir()?.join("driver-test"))?;
 updater.p.driver="9.0.0".into();
 updater.installed_driver=updater.p.driver.clone();
 updater.installed_engine=updater.p.engine.clone();
 updater.helper=true;
 updater.driver_updates.fixture();
 updater.plan_change("planDriverUpdate","9.1.0")?;
 let token=updater.pending_change.as_ref().unwrap().token.clone();
 updater.driver_updates=driver_updates::Check::default();
 assert!(updater.apply_components(&token).is_err());
 assert_eq!(updater.p.driver,"9.0.0");
 updater.driver_updates.fixture();
 updater.plan_change("planDriverUpdate","9.1.0")?;
 let token=updater.pending_change.as_ref().unwrap().token.clone();
 updater.apply_components(&token)?;
 assert!(updater.p.paused && updater.p.driver=="9.1.0");
 let error=updater.dispatch("install","").unwrap_err();
 assert!(format!("{error:#}").contains("Use the packaged app"));
 assert!(Manager::load(updater.dir.clone())?.p.paused && !control(b'?')?);
 println!("PASS: driver setup refused before download or elevation; pause persisted");Ok(())
}
""")
    launch('bootstrap',domain,str(plist)).check_returncode()
    try:
        subprocess.run(['cargo','test','--locked','--offline','--lib','user_notice','--','--nocapture'],cwd=root,check=True)
    finally:
        launch('bootout',job).check_returncode()
        assert launch('print',job).returncode != 0
        print('Verified disposable job removal')