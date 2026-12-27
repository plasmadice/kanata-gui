"""Run on macOS from the project root. Exercise Settings navigation without an engine."""
from pathlib import Path
import os
import subprocess
import tempfile

src = Path('macos/App.swift').read_text()
def replace_body(signature, body):
    global src
    start = src.index('{', src.index(signature)) + 1
    end = src.index('\n    }', start)
    src = src[:start] + body + src[end:]

# Suspend the worker before posting requests; inspect publication synchronously.
replace_body('static func main()', '''
        _ = NSApplication.shared
        let agent = Agent()
        agent.queue.suspend()
        agent.notice = "fixture"
        for (index, action) in ["refresh", "logs"].enumerated() {
            agent.send(action, "tab")
            guard agent.pending == index + 1, agent.progress == nil, agent.notice == "fixture" else {
                print("Tab navigation blocked controls or cleared feedback:", action)
                exit(1)
            }
        }
        agent.send("refresh")
        precondition(agent.progress != nil && agent.pending == 3)
        print("PASS: tab reads stay interactive; explicit refresh still locks controls")
        exit(0)''')
start = src.index('{', src.index('private func request(')) + 1
src = src[:start] + ' fatalError()' + src[src.index('\n}', start):]
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    probe = root / 'Probe.swift'
    probe.write_text(src)
    exe = root / 'TabProbe'
    subprocess.run(['xcrun', '--sdk', 'macosx', 'swiftc', '-swift-version', '5', '-parse-as-library', probe,
                    *[Path('macos') / (name + '.swift') for name in ('GUIUpdater', 'GUIInstaller', 'KanataUpdates', 'IconSelection', 'OnboardingTools', 'Privacy')], '-o', exe], check=True)
    policy = f'''(version 1)(allow default)(deny network-outbound)
        (deny file-read* file-write* (subpath "{Path.home()}/.config")
        (subpath "{Path.home()}/Library/Application Support/Kanata GUI"))'''
    subprocess.run(['sandbox-exec', '-p', policy, exe], check=True,
                   env=dict(os.environ, HOME=tmp, CFFIXED_USER_HOME=tmp, XDG_CONFIG_HOME=tmp))
