"""Exercise a mounted DMG against a previous local build, never the installed app."""
import hashlib, json, os, plistlib, shutil, subprocess as sp, sys, tempfile, time, uuid
from pathlib import Path


def inspect(app):
    sp.run(['codesign', '--verify', '--deep', '--strict', app], check=True)
    info = plistlib.loads((app/'Contents/Info.plist').read_bytes())
    assert info['CFBundleIdentifier'] == 'dev.kanata-gui.app'
    return info['CFBundleShortVersionString']


def check_new(app):
    version = inspect(app)
    assert {f.name for f in (app/'Contents/MacOS').iterdir()} == {'KanataGUI', 'kg-control'}, 'unexpected launcher or missing executable'
    assert not plistlib.loads((app/'Contents/Info.plist').read_bytes()).get('LSUIElement'), 'not a normal launchable app'
    resources = app/'Contents/Resources'
    for name in ('LICENSE', 'ThirdPartyNotices.txt'):
        assert (resources/name).is_file(), f'missing {name}'
        assert (resources/name).read_bytes() == (Path(__file__).resolve().parents[1]/name).read_bytes()
    for exe in (app/'Contents/MacOS').iterdir():
        assert b'/Users/' not in exe.read_bytes(), f'build machine path in {exe.name}'
    return version


def launch(app, home, settings, profile, current, domain):
    # cfprefsd ignores a temporary HOME. Re-identify only this verified disposable copy.
    sp.run(['plutil','-replace','CFBundleIdentifier','-string',domain,app/'Contents/Info.plist'],check=True)
    sp.run(['codesign','-f','-s','-','--options','runtime',app],check=True)
    sp.run(['codesign','--verify','--deep','--strict',app],check=True)
    # Use only a disposable home. Deny the live service, real settings and component setup.
    policy = f'''(version 1)(allow default)(deny network-outbound)
        (deny file-read* file-write* (subpath "/Library/KanataGUI")
          (subpath "{Path.home()}/.config") (subpath "{Path.home()}/Library/Application Support/Kanata GUI")
          (subpath "{Path.home()}/Library/Preferences/dev.kanata-gui.app.plist"))
        (deny file-write* (subpath "{Path.home()}/Applications")(subpath "/Applications"))
        (deny process-exec (literal "/usr/bin/osascript")(literal "/usr/bin/curl"))'''
    env = dict(os.environ, HOME=str(home), CFFIXED_USER_HOME=str(home), XDG_CONFIG_HOME=str(home/'.config'))
    args = ['sandbox-exec','-p',policy,app/'Contents/MacOS/KanataGUI','--background']
    with sp.Popen(args, env=env) as proc:
        try:
            time.sleep(3)
            assert proc.poll() is None, 'GUI exited early'
            assert json.loads(settings.read_bytes())['config'] == str(profile)
            if current:
                assert not (home/'Applications/Kanata GUI.app').exists()
                # Only the new GUI imports the selected path into its independent library.
                prefs = plistlib.loads(sp.check_output(['defaults','export',domain,'-']))
                assert str(profile) in prefs['SavedConfigurations']
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


def cycle(dmg, previous):
    previous_version = inspect(previous)
    checksum = Path(str(dmg)+'.sha256').read_text().strip()
    assert checksum == hashlib.sha256(dmg.read_bytes()).hexdigest()+'  '+dmg.name
    sp.run(['hdiutil','verify','-quiet',dmg],check=True)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        domain = "dev.kanata-gui.fixture." + uuid.uuid4().hex
        mount = root/'mount'
        mount.mkdir()
        home = root/'home'
        settings = home/'Library/Application Support/Kanata GUI/settings.json'
        settings.parent.mkdir(parents=True)
        (home/'Library/Preferences').mkdir()
        profile = home/'sample.kbd'
        source = b'(defsrc a) (deflayer base b)\n'
        profile.write_bytes(source)
        before = json.dumps(dict(config=str(profile), auto_start=False, paused=True, watch=False)).encode()
        settings.write_bytes(before)
        dest = root/'Applications/Kanata GUI.app'
        dest.parent.mkdir()
        sp.run(['hdiutil','attach','-quiet','-readonly','-nobrowse','-noautoopen','-mountpoint',mount,dmg],check=True)
        try:
            new = mount/dest.name
            version = check_new(new)
            assert tuple(map(int, previous_version.split('.'))) < tuple(map(int, version.split('.')))
            assert dmg.name in [f'Kanata-GUI-{version}-arm64{suffix}.dmg' for suffix in ('','-local','-adhoc')]
            if dmg.name.endswith('-adhoc.dmg'):
                for item in (new, new/'Contents/MacOS/kg-control'):
                    signature = sp.check_output(['codesign', '-dv', item], stderr=sp.STDOUT)
                    assert b'Signature=adhoc' in signature, 'unexpected signing identity'
            assert os.readlink(mount/'Applications') == '/Applications'
            # Simulate an existing 0.3.x install whose user removed the optional shortcut.
            sp.run(['defaults','write',domain,'LauncherShortcutOffered','-bool','true'],check=True)
            saved = None
            for src, expected in [(previous,previous_version),(new,version),(previous,previous_version),(new,version)]:
                if dest.exists(): shutil.rmtree(dest)
                sp.run(['ditto',src,dest],check=True)
                assert inspect(dest) == expected
                launch(dest,home,settings,profile,src==new,domain)
                if src == new and saved is None:
                    saved = {str(profile): 'Laptop', str(home/'other.kbd'): 'Office'}
                    sp.run(['defaults','write',domain,'SavedConfigurations','-dict',
                            str(profile),'Laptop',str(home/'other.kbd'),'Office'],check=True)
                if saved is not None:
                    assert plistlib.loads(sp.check_output(['defaults','export',domain,'-']))['SavedConfigurations'] == saved
                assert settings.read_bytes() == before and profile.read_bytes() == source
                print('PASS: installed and launched',expected,'with original settings and config',flush=True)
        finally:
            sp.run(['defaults','delete',domain],stderr=sp.DEVNULL)
            sp.run(['hdiutil','detach','-quiet',mount],check=True)


if __name__ == '__main__':
    if not __debug__: raise SystemExit('Do not disable release assertions')
    cycle(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
