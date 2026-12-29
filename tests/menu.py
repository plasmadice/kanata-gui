"""Run from repo root on macOS. Exercise the real status menu without service calls."""
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import uuid

src = Path('macos/App.swift').read_text()


def body(signature, replacement, indent='    '):
    global src
    start = src.index('{', src.index(signature)) + 1
    end = src.index('\n' + indent + '}', start)
    src = src[:start] + replacement + src[end:]


body('private func request(', ' fatalError()', '')
body('func send(_ action:', ' events.append(action)')
# Record the update entry point, not its network or feedback side effects.
body('func checkEnabledUpdates()', ' events.append("checkEnabledUpdates")')
src = src.replace('    static func main()', '    var events: [String] = []\n    static func main()', 1)
src = src.replace('UNUserNotificationCenter.current()', 'nil as UNUserNotificationCenter?')
body('static func main()', r'''
        _ = NSApplication.shared
        let agent = Agent()
        agent.item.isVisible = false
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as! String
        agent.updateMenu()
        precondition(!agent.item.menu!.items[0].isEnabled)
        precondition(!agent.item.menu!.item(withTitle: "Open Config")!.isEnabled)
        for running in [true, false, true] {
            agent.state = Snapshot(running:running, installed:true, helper:true, extension:true,
                driverHelper:true, input:"", access:"", config:"/fixture.kbd", valid:"", error:"", notice:"",
                livePrivacy:0, accessAction:"", lostGrant:"", engine:"", driver:"", installedEngine:"1",
                installedDriver:"2", variant:"Standard", installedVariant:"Standard", recommended:"",
                kanataStage:nil, change:nil, reviewHash:nil, profileReview:nil,
                kanataUpdate:.init(enabled:false, installed:"1", status:"idle", error:"",
                                   downloadError:nil, latest:nil, prereleases:[]),
                driverUpdate:.init(checking:false, checked:false, installed:"2", notice:"", available:nil, error:nil),
                engines:[], drivers:[], interval:1, watch:false, reload:false, autoStart:false,
                logs:[], report:"", capture:false, selected:false, native:[], listError:"", saveToken:"", devices:[])
            agent.failure = running ? "" : "fixture"
            agent.offeredVersion = running ? nil : "9.0.0"
            agent.updateMenu()
            let menu = agent.item.menu!
            menu.update()
            let rows = menu.items
            let titles = rows.filter { !$0.isSeparatorItem }.map(\.title)
            var expected = [running ? "Pause" : "Resume", "Kanata GUI \(version)", "Check for updates", agent.state!.status]
            if !running { expected.append("View Error…") }
            expected += ["Open Config", "Settings…"]
            if !running { expected.append("Update...") }
            expected.append("Quit Kanata GUI")
            guard titles == expected else { print("Unexpected menu:", titles); exit(1) }
            precondition(rows[0].isEnabled && rows[2].isEnabled && rows.last!.keyEquivalent == "q")
            precondition(rows.prefix(3).map(\.title) == Array(expected.prefix(3)))
            precondition(rows.last!.title == "Quit Kanata GUI" && !rows.contains { $0.isHidden })
            precondition(!rows[1].isEnabled && rows[1].action == nil && rows[1].keyEquivalent.isEmpty)
            let open = menu.indexOfItem(withTitle: "Open Config")
            precondition(rows[open].isEnabled && rows[open].keyEquivalent.isEmpty)
            agent.events = []
            for index in [0, 2, open] { menu.performActionForItem(at: index) }
            precondition(agent.events == [running ? "pause" : "resume", "checkEnabledUpdates", "openConfig"])
            print("PASS", titles, agent.events)
        }''')

with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    probe = root / 'Probe.swift'
    probe.write_text(src)
    plist = root / 'Info.plist'
    version = plistlib.loads(Path('macos/Info.plist').read_bytes())['CFBundleShortVersionString']
    plist.write_bytes(plistlib.dumps(dict(CFBundleIdentifier='test.menu.' + uuid.uuid4().hex,
                                         CFBundleShortVersionString=version)))
    exe = root / 'MenuProbe'
    modules = ('GUIUpdater', 'GUIInstaller', 'KanataUpdates', 'IconSelection', 'OnboardingTools', 'Privacy')
    subprocess.run(['xcrun', '--sdk', 'macosx', 'swiftc', '-swift-version', '5', '-parse-as-library', probe,
                    *[Path('macos') / (name + '.swift') for name in modules],
                    '-Xlinker', '-sectcreate', '-Xlinker', '__TEXT', '-Xlinker', '__info_plist',
                    '-Xlinker', plist, '-o', exe], check=True)
    policy = f'''(version 1)(allow default)(deny network-outbound)
        (deny file-read* file-write* (subpath "{Path.home()}/.config")
        (subpath "{Path.home()}/Library/Application Support/Kanata GUI"))'''
    subprocess.run(['sandbox-exec', '-p', policy, exe], check=True, timeout=30,
                   env=dict(os.environ, HOME=tmp, CFFIXED_USER_HOME=tmp, XDG_CONFIG_HOME=tmp))
