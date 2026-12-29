"""Run from repo root on a logged-in English Mac with keyboard navigation.
Uses only a temporary Settings view. Does not run the engine or open links.
"""
from pathlib import Path
import os
import subprocess
import tempfile

src = 'import Vision\n' + Path('macos/App.swift').read_text()


def replace_body(signature, body):
    global src
    start = src.index('{', src.index(signature)) + 1
    end = src.index('\n    }', start)
    src = src[:start] + body + src[end:]


# Record dispatch instead of executing actions. No Rust bridge or service access.
src = src.replace('    func send(_ action:', '    var events: [String] = []\n    func send(_ action:', 1)
replace_body('func send(_ action:', ' events.append(action + ":" + value)')
replace_body('static func main()', r'''
        _ = NSApplication.shared
        let agent = Agent()
        func publish(_ enabled: Bool) {
            agent.state = Snapshot(running:false, installed:true, helper:true, extension:true,
                driverHelper:true, input:"", access:"", config:"", valid:"", error:"", notice:"",
                livePrivacy:0, accessAction:"", lostGrant:"", engine:"TestEngine", driver:"TestDriver",
                installedEngine:"1", installedDriver:"2", variant:"Standard", installedVariant:"Standard",
                recommended:"", kanataStage:nil, change:nil, reviewHash:nil, profileReview:nil,
                kanataUpdate:.init(enabled:enabled, installed:"1", status:"idle", error:"",
                                   downloadError:nil, latest:nil, prereleases:[]),
                engines:["TestEngine"], drivers:["TestDriver"], interval:1, watch:false, reload:false,
                autoStart:false, logs:[], report:"", capture:false, selected:false, native:[],
                listError:"", saveToken:"", devices:[])
        }
        publish(true)
        let win = NSPanel(contentRect:NSRect(x:0,y:0,width:660,height:1600),
                          styleMask:[.titled,.nonactivatingPanel], backing:.buffered, defer:false)
        let host = NSHostingView(rootView:SettingsView(agent:agent)
            .environment(\.openURL, OpenURLAction { _ in .discarded }))
        win.contentView = host
        win.setFrameOrigin(NSPoint(x:-11000,y:-11000))
        win.makeKeyAndOrderFront(nil)
        func wait(_ seconds:Double = 0.5) {
            RunLoop.current.run(until:Date(timeIntervalSinceNow:seconds))
            host.layoutSubtreeIfNeeded()
        }
        func require(_ ok:Bool, _ message:String) {
            if !ok { print("FAIL", message, agent.events); exit(1) }
        }
        var rows: [(String, NSPoint)] = []
        func point(_ label:String) -> NSPoint {
            guard let p = rows.first(where:{ $0.0.contains(label) }) else {
                print("Missing", label, rows.map(\.0)); exit(1)
            }
            return p.1
        }
        func click(_ label:String, x:CGFloat? = nil) {
            var p = point(label)
            if let x { p.x = x }
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                NSApp.sendEvent(NSEvent.mouseEvent(with:type, location:host.convert(p,to:nil),
                    modifierFlags:[], timestamp:ProcessInfo.processInfo.systemUptime,
                    windowNumber:win.windowNumber, context:nil, eventNumber:1, clickCount:1, pressure:1)!)
            }
            wait(0.2)
        }
        func space(_ label:String) {
            require(win.isKeyWindow, "fixture needs key status")
            win.recalculateKeyViewLoop()
            for _ in 0..<40 {
                win.selectNextKeyView(nil)
                wait(0.08)
                guard let v = win.firstResponder as? NSView else { continue }
                let frame = v.convert(v.bounds,to:host)
                guard abs(frame.midY-point(label).y)<6, frame.midX<60 else { continue }
                for type in [NSEvent.EventType.keyDown,.keyUp] {
                    win.sendEvent(NSEvent.keyEvent(with:type, location:.zero, modifierFlags:[],
                        timestamp:ProcessInfo.processInfo.systemUptime, windowNumber:win.windowNumber,
                        context:nil, characters:" ", charactersIgnoringModifiers:" ", isARepeat:false, keyCode:49)!)
                    wait(0.12)
                }
                print("Space", label, frame)
                return
            }
            print("Unreachable", label); exit(1)
        }
        let e = "Kanata engine", d = "Virtual keyboard driver"
        func views(_ view:NSView) -> [NSView] { [view] + view.subviews.flatMap(views) }
        func updateSwitch() -> NSSwitch? {
            views(host).compactMap { $0 as? NSSwitch }.first {
                abs($0.convert($0.bounds,to:host).midY-point("Check for Kanata updates").y)<6
            }
        }
        func check(_ engine:Bool, _ driver:Bool, enabled:Bool = true) {
            wait()
            let rep = host.bitmapImageRepForCachingDisplay(in:host.bounds)!
            host.cacheDisplay(in:host.bounds,to:rep)
            let req = VNRecognizeTextRequest()
            req.usesLanguageCorrection = false
            try! VNImageRequestHandler(cgImage:rep.cgImage!).perform([req])
            rows = req.results!.map { r in
                (r.topCandidates(1)[0].string, NSPoint(x:host.bounds.width*r.boundingBox.midX,
                                                     y:host.bounds.height*(1-r.boundingBox.midY)))
            }
            let labels = rows.map(\.0).joined(separator:"|")
            for label in [e,d,"Installed: 1","Installed: 2","Your Config","Privacy & Security","Startup","Icons","Application"] {
                require(labels.contains(label), label)
            }
            for label in ["TestEngine","Kanata release","Kanata binary","Check for Kanata updates"] {
                require(labels.contains(label) == engine, label)
            }
            for label in ["TestDriver","Driver release","Driver extension","Driver helper","Extensions","Refresh"] {
                require(labels.contains(label) == driver, label)
            }
            require(point(d).y-point(e).y > (engine ? 100 : 30), "engine spacing")
            require(point("Privacy & Security").y-point(d).y > (driver ? 100 : 30), "driver spacing")
            if engine { require(updateSwitch()?.state == (enabled ? .on : .off), "update value") }
            print("PASS engine",engine,"driver",driver,"header positions",point(e).y,point(d).y)
        }
        check(false,false)
        space(e); check(true,false)
        click(d,x:300); check(true,true)
        click(e,x:35); check(false,true)
        click(d); check(false,false)
        space(d); check(false,true)
        click(e,x:300); check(true,true)
        require(agent.events.isEmpty,"disclosure triggered an action")
        click("Extensions"); click("Refresh"); click("Check for Updates")
        updateSwitch()!.performClick(nil); wait()
        require(agent.events == ["extensions:","refresh:","checkKanataUpdate:","updateChecks:false"],"nested actions")
        publish(false)
        check(true,true,enabled:false)
        click(d,x:35); check(true,false,enabled:false)
        click(e); check(false,false)
        agent.revealEngineUpdates = true
        check(true,false,enabled:false)
        require(!agent.revealEngineUpdates,"reveal not consumed")
        click(d); check(true,true,enabled:false)
        click("Refresh"); updateSwitch()!.performClick(nil); wait()
        require(agent.events.suffix(2) == ["refresh:","updateChecks:true"],"actions after reopen")
        print("PASS dispatch",agent.events)
        exit(0)''')
start = src.index('{', src.index('private func request(')) + 1
src = src[:start] + ' fatalError()' + src[src.index('\n}', start):]
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    probe = root / 'Probe.swift'
    probe.write_text(src)
    exe = root / 'DisclosureProbe'
    modules = ('GUIUpdater', 'GUIInstaller', 'KanataUpdates', 'IconSelection', 'OnboardingTools', 'Privacy')
    subprocess.run(['xcrun', '--sdk', 'macosx', 'swiftc', '-swift-version', '5', '-parse-as-library', probe,
                    *[Path('macos') / (name + '.swift') for name in modules], '-o', exe], check=True)
    policy = f'''(version 1)(allow default)(deny network-outbound)
        (deny file-read* file-write* (subpath "{Path.home()}/.config")
        (subpath "{Path.home()}/Library/Application Support/Kanata GUI"))'''
    subprocess.run(['sandbox-exec', '-p', policy, exe, '-AppleKeyboardUIMode', '3'], check=True,
                   timeout=60, env=dict(os.environ, HOME=tmp, CFFIXED_USER_HOME=tmp, XDG_CONFIG_HOME=tmp))
