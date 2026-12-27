"""Build disposable sealed, inert app bundles. Never launch a GUI or touch Applications."""
from pathlib import Path
import tempfile, subprocess, plistlib, hashlib, json


def run(*args):
    subprocess.run(args, check=True)


with tempfile.TemporaryDirectory(suffix='.noindex') as temp:
    root = Path(temp).resolve()
    fixture = root / 'empty.c'
    fixture.write_text('int main(void){return 0;}\n')
    for folder, version, build in [('old', '0.9.9', '2'), ('new', '0.10.0', '3')]:
        app = root / folder / 'Kanata GUI.app'
        mac = app / 'Contents/MacOS'
        mac.mkdir(parents=True)
        info = plistlib.loads(Path('macos/Info.plist').read_bytes())
        info.update(CFBundleShortVersionString=version, CFBundleVersion=build)
        (app / 'Contents/Info.plist').write_bytes(plistlib.dumps(info))
        for binary in ['KanataGUI', 'kg-control']:
            run('xcrun', 'clang', '-arch', 'arm64', '-mmacosx-version-min=14.0', fixture, '-o', mac / binary)
        run('codesign', '-fs', '-', '--options', 'runtime', mac / 'kg-control')
        run('codesign', '-fs', '-', '--options', 'runtime', app)
    name = 'Kanata-GUI-0.10.0-arm64-adhoc.dmg'
    image = root / name
    run('hdiutil', 'create', '-quiet', '-fs', 'HFS+', '-format', 'UDZO', '-srcfolder', root / 'new', image)
    (root / 'release.json').write_text(json.dumps(dict(tag_name='v0.10.0', immutable=True, draft=False, prerelease=False,
        assets=[dict(state='uploaded', size=image.stat().st_size, name=name,
                     digest='sha256:' + hashlib.sha256(image.read_bytes()).hexdigest(),
                     browser_download_url='https://github.com/plasmadice/kanata-gui/releases/download/v0.10.0/' + name)])))
    # A sealed app can still lie about its minimum OS.
    bad = root / 'new/Kanata GUI.app'
    run('xcrun', 'clang', '-arch', 'arm64', '-mmacosx-version-min=15.0', fixture, '-o', bad / 'Contents/MacOS/KanataGUI')
    run('codesign', '-fs', '-', '--options', 'runtime', bad)
    run('target/gui-tests', '--reject', bad)
    settings = root / 'old/settings.json'
    settings.write_text('untouched')
    run('target/gui-tests', '--fixture', root)
    assert settings.read_text() == 'untouched'
    print('PASS adjacent settings unchanged')
    # Separate non-activating marker app, never launch the candidate or the real bundle ID.
    import uuid, time
    marker = root / 'reopened'
    app = root / 'Open Fixture.app'
    mac = app / 'Contents/MacOS'
    mac.mkdir(parents=True)
    info = dict(CFBundleIdentifier='dev.kanata-gui.test.' + uuid.uuid4().hex,
                CFBundlePackageType='APPL', CFBundleExecutable='Marker', LSBackgroundOnly=True)
    (app / 'Contents/Info.plist').write_bytes(plistlib.dumps(info))
    fixture.write_text('#include <stdio.h>\nint main(void){return !fopen(' + json.dumps(str(marker)) + ',"wx");}\n')
    run('xcrun', 'clang', fixture, '-o', mac / 'Marker')
    run('codesign', '-fs', '-', '--options', 'runtime', app)
    run('target/gui-tests', '--reopen', app)
    for _ in range(100):
        if marker.exists():
            break
        time.sleep(0.1)
    assert marker.exists(), 'Launch Services did not open the marker'
    print('PASS post-exit Launch Services reopen')
