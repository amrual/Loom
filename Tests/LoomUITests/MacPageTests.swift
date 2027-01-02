import AppKit
import XCTest
import LoomApp
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomCoreAnimationCA
@_spi(LoomTools) @testable import LoomUI

private final class AppDrag: NSObject, LoomAppDragSource {
    let appDragToken = "token"
    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation { .copy }
}

private final class PageSlot: LoomNativeControl {
    let view: LoomPlatformView = NSView()
    let followsAncestorOpacity: Bool
    init(_ page: LoomPlatformView? = nil, fades: Bool = false) {
        followsAncestorOpacity = fades
        if let page { view.addSubview(page) }
    }
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
}

private final class HostWheel: NSEvent {
    private let distance: CGFloat, step: NSEvent.Phase
    init(_ distance: CGFloat, _ step: NSEvent.Phase) { (self.distance, self.step) = (distance, step); super.init() }
    required init?(coder: NSCoder) { fatalError() }
    override var type: NSEvent.EventType { .scrollWheel }
    override var scrollingDeltaX: CGFloat { distance }
    override var scrollingDeltaY: CGFloat { 0 }
    override var phase: NSEvent.Phase { step }
    override var momentumPhase: NSEvent.Phase { [] }
    override var hasPreciseScrollingDeltas: Bool { true }
    override var modifierFlags: NSEvent.ModifierFlags { [] }
    override var locationInWindow: NSPoint { NSPoint(x: 50, y: 50) }
}

@available(macOS 26.0, *)
extension LoomHostedControl: LoomHostedGlassGroup {
    private var container: NSGlassEffectContainerView { view as! NSGlassEffectContainerView }
    public func add(_ glass: LoomHostedGlass) { container.contentView?.addSubview(glass.view) }
    public func remove(_ glass: LoomHostedGlass) { glass.view.removeFromSuperview() }
    public func setOrder(_ glasses: [LoomHostedGlass]) -> Bool { container.contentView?.subviews = glasses.map(\.view); return true }
    public func place(_ glass: LoomHostedGlass, frame: CGRect, transition: LoomGlassTransition?) -> [CALayer] { glass.view.frame = frame; return [glass.view.layer].compactMap { $0 } }
    public func press(_ glass: LoomHostedGlass, transform: CATransform3D, spring: LoomSpring?) { glass.view.layer?.transform = transform }
    public func layout(size: CGSize) { view.frame.size = size; container.contentView?.frame = view.bounds }
}

final class MacPageTests: XCTestCase, PageEvents {
    var readyCount = 0
    var tickets: [Ticket] = [], closesOnMedia = false
    var releases: [Ticket] = []
    var failures: [PageFailure] = []

    func ready(_ page: Page) { readyCount += 1 }
    func action(_ page: Page, name: String, arguments: [LoomApp.Value]) {}
    func call(_ page: Page, request: Request, library: String, function: String, arguments: [LoomApp.Value]) {}
    func mediaNeeded(_ page: Page, ticket: Ticket, source: String, request: MediaRequest) { tickets.append(ticket); if closesOnMedia { page.close() } }
    func mediaReleased(_ page: Page, ticket: Ticket) { releases.append(ticket) }
    func failed(_ page: Page, failure: PageFailure) { failures.append(failure) }

    private func drain() {
        let done = expectation(description: "window queue")
        DispatchQueue.main.async { done.fulfill() }
        wait(for: [done], timeout: 1)
    }

    private func shows(_ image: CGImage, in layer: CALayer) -> Bool {
        layer.contents as AnyObject? === image || layer.sublayers?.contains { shows(image, in: $0) } == true
    }

    private func context(_ theme: LoomTheme, _ page: String?) -> LoomUIContext {
        var context = LoomUIContext(theme: theme, localize: { $0 })
        context.platform.directPage = page == "default" ? nil : page
        return context
    }

    private func pixels(_ app: LoomApplicationPage) throws -> Data {
        app.platformView.updateNow()
        let image = try XCTUnwrap(LoomLayerSnapshot.image(of: try XCTUnwrap(app.platformView.layer), native: (2, LoomRasterSpace.sRGB)))
        return try XCTUnwrap(image.dataProvider?.data as Data?)
    }

    func testTheTreeForToolsIsTheSameOnBothPages() throws {
        let document = try LoomCompiler.compile("""
        state name = "Anna"
        VStack(alignment: .leading, spacing: 4) {
            Text("Hello " + name).id("title").color(.accent)
            HStack { Button("Go") { }.id("go"); Rect().frame(width: 20, height: 20).offset(x: 6).onTap { } }
            if name == "Anna" { Text("only Anna").padding(4).id("only") }
            TextField("Word").id("word").frame(width: 120, height: 24)
            ScrollView { List(spacing: 0) { for i in range(40) key i { Text("row " + str(i)).id("row" + str(i)) }.rowHeight(20) } }.frame(height: 80).id("list")
        }.fillWidth()
        """, trust: .app)
        var found: [[[String: Any]]] = []
        for original in [true, false] {
            let app = LoomApplicationPage(id: "tools", document: document, context: context(.light, original ? nil : "tools"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 240, height: 300), trust: .app)
            defer { app.page?.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let page = try XCTUnwrap(app.platformView)
            page.updateNow()
            app.handle("none")
            let rows = page.agentTree(limit: 400, details: true)
            XCTAssertEqual(page.agentTree(limit: 400, details: true, element: "title").map { $0["id"] as? String }, ["title"])
            XCTAssertEqual(page.inspectionRows().count, rows.count)
            found.append(rows)
        }
        XCTAssertGreaterThan(found[0].count, 10)
        XCTAssertEqual(found[0] as NSArray, found[1] as NSArray)
    }

    func testAHiddenPageDoesNotCountFrames() throws {
        let document = try LoomCompiler.compile("import time\nstate ms = 0 from time.frame()\nText(str(ms))", trust: .app)
        let app = LoomApplicationPage(id: "frames", document: document, context: context(.light, nil), initialState: [:], frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        defer { app.page?.close() }
        let view = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let clock = LoomFrameClock(view: view)
        let stop = clock.add(maxFps: 0) { _ in }
        defer { stop() }
        view.session.activateSources()
        for (visible, times, counted) in [(true, [0, 0.1], 100), (false, [5, 5.1], 100), (true, [10, 10.1], 200)] {
            clock.visibilityOverride = visible
            clock.refresh()
            for time in times {
                XCTAssertTrue(view.session.render([.double(100), .double(100), .double(view.session.clock + 100 + time), .int(1), .double(1), .int(0), .null, .int(0)], []))
            }
            XCTAssertEqual(view.session.value(of: "ms"), .int(counted))
        }
    }

    private func assertBothPagesDrawAlike(_ id: String, _ document: Document, _ frame: CGRect, images: () -> LoomImageSource? = { nil }, line: UInt = #line,
                                          draw: ((LoomApplicationPage) throws -> [Data])? = nil) throws {
        for theme in [LoomTheme.light, .dark] {
            var pictures: [[Data]] = []
            for original in [true, false] {
                let app = LoomApplicationPage(id: id, document: document, context: context(theme, original ? nil : id), initialState: [:], frame: frame, images: images(), trust: .app)
                defer { app.page?.close() }
                XCTAssertTrue(app.platformView is LoomMacPageView, line: line)
                app.startSources()
                pictures.append(try draw?(app) ?? [pixels(app)])
            }
            for picture in pictures[0] { XCTAssertTrue(picture.contains { $0 != picture[0] }, line: line) }
            XCTAssertEqual(pictures[0], pictures[1], line: line)
        }
    }

    private func window(_ frame: CGRect, _ content: NSView) -> NSWindow {
        let window = NSWindow(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView = content
        return window
    }

    private func fails(_ reason: PageFailure.Reason, _ body: @autoclosure () throws -> Void, line: UInt = #line) {
        XCTAssertThrowsError(try body(), line: line) { XCTAssertEqual(($0 as? PageFailure)?.reason, reason, line: line) }
    }

    func testAHostReadsTheStyleOfANamedElementOnADirectPage() throws {
        let document = try LoomCompiler.compile("""
            state size = 15
            VStack {
                Text(spans: [["text": "Slide to confirm"]]).font(size: size, weight: .bold).foreground(.red).id("label")
            }
            """)
        var inks: [String] = []
        for original in [true, false] {
            let app = LoomApplicationPage(id: "style", document: document, context: context(.light, original ? nil : "style"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 220, height: 60), trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.startSources()
            host.updateNow()
            for size in [15, 18] as [CGFloat] {
                app.set(["size": .double(Double(size))])
                host.updateNow()
                let style = try XCTUnwrap(host.visualStyle(ofElement: "label"))
                XCTAssertEqual(style.font.size, size)
                inks.append("\(style.spans) \(style.font) \(String(describing: style.foreground))")
            }
            XCTAssertNil(host.visualStyle(ofElement: "absent"))
        }
        XCTAssertEqual(Array(inks.prefix(2)), Array(inks.suffix(2)))
    }

    func testARowThatMovesOnADirectPageStartsItsMoveNow() throws {
        let document = try LoomCompiler.compile("""
            state loading = true
            HStack { Spacer(); Rect().fill(.accent).frame(width: 7, height: 12); if loading { Rect().frame(width: 60, height: 12) } }.fillWidth()
            """)
        let app = LoomApplicationPage(id: "row", document: document, context: context(.light, "row"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 40), trust: .app)
        let shown = window(CGRect(x: 0, y: 0, width: 200, height: 40), app.platformView)
        defer { shown.contentView = nil }
        app.platformView.structuralAnimation = 5
        app.startSources()
        app.platformView.updateNow()
        app.set(["loading": false])
        app.platformView.updateNow()
        var layers = [try XCTUnwrap(app.platformView.layer)], moves: [CAAnimation] = []
        while let layer = layers.popLast() {
            layers += layer.sublayers ?? []
            moves += layer.animationKeys()?.filter { $0.contains("translation") }.compactMap(layer.animation(forKey:)) ?? []
        }
        XCTAssertFalse(moves.isEmpty)
        for move in moves { XCTAssertEqual(move.beginTime, CACurrentMediaTime(), accuracy: 2) }
    }

    func testAPageThatGetsItsSizeLaterDrawsInTheColorsOfItsTheme() throws {
        let document = try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()")
        var theme = LoomTheme.dark
        theme.colors["accent"] = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
        let frame = CGRect(x: 0, y: 0, width: 40, height: 40)
        var pictures: [Data] = []
        for first in [frame, .zero] {
            let app = LoomApplicationPage(id: "late", document: document, context: context(theme, "late"), initialState: [:], frame: first, trust: .app)
            defer { app.page?.close() }
            if !first.isEmpty { pictures.append(try pixels(app)) }
            app.startSources()
            app.update(context: context(theme, "late"), themeOnly: true)
            app.platformView.frame = frame
            pictures.append(try pixels(app))
        }
        XCTAssertEqual(Set(pictures).count, 1)
    }

    func testAnInsetFromAnUpdateIsShownAndTheFirstRowsOpenWithoutAMove() throws {
        let document = try LoomCompiler.compile("""
            state ready = false
            ScrollView { VStack { if ready { Rect().fill(.accent).frame(height: 40).fillWidth().id("row") } } }.fillWidth().fillHeight()
            """)
        let app = LoomApplicationPage(id: "inset", document: document, context: context(.light, "inset"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
        app.platformView.structuralAnimation = 5
        app.startSources()
        app.platformView.onUpdate = { [weak app] _ in app?.platformView.setScrollInsets(top: 50, bottom: 0) }
        app.set(["ready": true])
        let shown = window(CGRect(x: 0, y: 0, width: 200, height: 200), app.platformView)
        defer { shown.contentView = nil }
        app.platformView.needsLayout = true
        app.platformView.layoutSubtreeIfNeeded()
        let root = try XCTUnwrap(app.platformView.layer)
        var layers = [root], tops: [CGFloat] = []
        while let layer = layers.popLast() {
            layers += layer.sublayers ?? []
            if layer.bounds.size == CGSize(width: 200, height: 40) { tops.append(layer.convert(layer.bounds, to: root).minY) }
            XCTAssertEqual(layer.animationKeys() ?? [], [])
        }
        XCTAssertEqual(tops, [50])
    }

    func testMacPageDestination() throws {
        let document = try LoomCompiler.compile("""
            state enabled = false
            VStack {
                Button("Notifications") { enabled = !enabled }
                Rect().fill(enabled ? .accent : .background).frame(width: 120, height: 36)
            }.fillWidth().fillHeight()
            """)
        for theme in [LoomTheme.light, .dark] {
            for direct in [false, true] {
                var mounted: LoomPlatformView?
                let destination = LoomPlatformView.destination(id: "preferences", document: document, context: context(theme, direct ? "preferences" : nil),
                                                       frame: CGRect(x: 0, y: 0, width: 240, height: 160), trust: .app) { (host: LoomPlatformView) in mounted = host }
                let page = try LoomApp.open(document: "preferences", in: destination, values: [:], environment: .init(), events: self)
                let host = try XCTUnwrap(mounted)
                let window = self.window(host.frame, host)
                defer { window.close() }
                host.layoutSubtreeIfNeeded()
                (host as? LoomMacPageView)?.updateNow()
                let session = try XCTUnwrap((host as? LoomMacPageView)?.session)
                XCTAssertTrue(host is LoomMacPageView)
                if direct { XCTAssertNil(session.root); XCTAssertTrue(host.subviews.isEmpty) }
                let count = readyCount
                drain()
                XCTAssertEqual(readyCount, count + 1)
                let root = try XCTUnwrap(host.layer)
                let native = (scale: CGFloat(2), space: CGColorSpaceCreateDeviceRGB())
                let before = try XCTUnwrap(LoomLayerSnapshot.image(of: root, native: native)?.dataProvider?.data as Data?)
                try page.set(["enabled": .bool(true)])
                host.layoutSubtreeIfNeeded()
                (host as? LoomMacPageView)?.updateNow()
                XCTAssertEqual(session.value(of: "enabled"), .bool(true))
                let after = try XCTUnwrap(LoomLayerSnapshot.image(of: root, native: native)?.dataProvider?.data as Data?)
                XCTAssertNotEqual(before, after)
                let button = try XCTUnwrap(host.accessibilityChildren()?.compactMap { $0 as? LoomAccessibilityElement }.first { $0.accessibilityLabel() == "Notifications" })
                XCTAssertFalse(button.accessibilityFrame().isEmpty)
                XCTAssertTrue(button.accessibilityPerformPress())
                XCTAssertEqual(session.value(of: "enabled"), .bool(false))
                host.setFrameSize(CGSize(width: 320, height: 240))
                try page.update(.init(direction: .rightToLeft, reducedMotion: true))
                XCTAssertEqual(host.userInterfaceLayoutDirection, .rightToLeft)
                XCTAssertTrue(failures.isEmpty)
                page.close()
                if direct {
                    XCTAssertNil(session.handle)
                    XCTAssertFalse(button.accessibilityPerformPress())
                }
                fails(.stale, try page.set([:]))
            }
        }
    }
    func testTheAppsOwnDragDropsOnAViewThatNamesIt() throws {
        let document = try LoomCompiler.compile(#"state note = ""; Rect().frame(width: 80, height: 40).dropKinds("app").onDrop { note = text }"#)
        for direct in [false, true] {
            var context = LoomUIContext(theme: .light, localize: { $0 })
            context.platform.directPage = direct ? "drop" : nil
            let app = LoomApplicationPage(id: "drop", document: document, context: context, initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 80, height: 40), trust: .app)
            app.startSources()
            let host: NSView = app.platformView
            XCTAssertTrue(host is LoomMacPageView)
            let window = self.window(host.frame, host)
            defer { window.close() }
            host.layoutSubtreeIfNeeded()
            app.platformView.updateNow()
            let drag = ShieldDraggingInfo(files: [], location: host.convert(CGPoint(x: 40, y: 20), to: nil), window: window)
            drag.draggingPasteboard.clearContents()
            drag.draggingPasteboard.setString("token", forType: .loomAppDrag)
            XCTAssertEqual(host.draggingEntered(drag), [], "another program can write the type, it has no source here")
            host.draggingExited(drag)
            drag.draggingSource = AppDrag()
            XCTAssertEqual(host.draggingEntered(drag), .copy)
            XCTAssertTrue(host.performDragOperation(drag))
            XCTAssertEqual(app.value(of: "note"), .string("token"))
        }
    }

    func testMacPageRefusesUntrustedDestinations() throws {
        let document = try LoomCompiler.compile("Text(\"page\")")
        for version: ((String) -> UInt64?)? in [nil, { _ in 1 }] {
            let destination = LoomPlatformView.destination(id: "edit", document: document, context: context(.light, "edit"), frame: .zero, trust: .untrusted,
                                                   mediaVersion: version) { (_: LoomPlatformView) in XCTFail("unexpected mount") }
            XCTAssertThrowsError(try LoomApp.open(document: "edit", in: destination, values: [:], environment: .init(), events: self)) {
                XCTAssertEqual(($0 as? PageFailure)?.reason, .refused)
            }
        }
    }
    func testMacPageDeliversPictures() throws {
        let doc = try LoomCompiler.compile(#"Image("peer:1").frame(width: 30, height: 30)"#)
        var host: LoomPlatformView?
        let destination = LoomPlatformView.destination(id: "photos", document: doc, context: context(.light, "photos"),
                                               frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app,
                                               mediaVersion: { $0 == "peer:1" ? 7 : nil }) { (view: LoomPlatformView) in host = view }
        let page = try LoomApp.open(document: "photos", in: destination, values: [:], environment: .init(), events: self)
        XCTAssertTrue(host is LoomMacPageView)
        drain()
        XCTAssertEqual(tickets.count, 1)
        XCTAssertEqual(readyCount, 0)
        let ticket = try XCTUnwrap(tickets.first)
        let root = try XCTUnwrap(host?.layer)
        let native = (scale: CGFloat(2), space: CGColorSpaceCreateDeviceRGB())
        let before = try XCTUnwrap(LoomLayerSnapshot.image(of: root, native: native)?.dataProvider?.data as Data?)
        let pixels = Data([0, 0, 255, 255])
        fails(.stale, try page.deliver(ticket, result: .success(Media(width: 1, height: 1, stride: 4, format: .premultipliedBGRA8, version: 6, pixels: pixels))))
        try page.deliver(ticket, result: .success(Media(width: 1, height: 1, stride: 4, format: .premultipliedBGRA8, version: 7, pixels: pixels)))
        let after = try XCTUnwrap(LoomLayerSnapshot.image(of: root, native: native)?.dataProvider?.data as Data?)
        XCTAssertNotEqual(before, after)
        XCTAssertEqual(readyCount, 1)
        page.close()
        XCTAssertEqual(releases.count, 1)
        XCTAssertTrue(releases.first === ticket)
        closesOnMedia = true
        let closing = try LoomApp.open(document: "photos", in: destination, values: [:], environment: .init(), events: self)
        try XCTUnwrap(host as? LoomMacPageView).updateNow()
        XCTAssertEqual(releases.count, 2)
        fails(.stale, try closing.set([:]))
    }
    func testAccountHeaderAcceptsProvidersBeforeOrAfterMount() throws {
        let avatar = "settingsRoot:avatar:1:peer:2:letters:22"
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Sidebar", functions: [
            LoomFunction("header", kind: .source, access: .app, summary: "Account"),
            LoomFunction("destination", kind: .source, access: .app, summary: "Selection")
        ])])
        var header, destination: ((LoomApp.Value) -> Void)?
        libraries.implementSource("probe.header") { _, _, send in header = send; return { header = nil } }
        libraries.implementSource("probe.destination") { _, _, send in destination = send; return { destination = nil } }
        let doc = try LoomCompiler.compile("""
            meta background = "clear"
            meta containerBackground = "listBackground"
            meta host = "SettingsUI.SettingsRootHost"
            import probe
            state header = nil from probe.header()
            state destination = nil from probe.destination()
            state selected = ""
            on change(name) { if name == "destination" { selected = destination.screen ?? "" } }
            VStack {
                if header != nil {
                    HStack {
                        Image(header.avatar).frame(width: 54, height: 54)
                        Media(header.video).frame(width: 54, height: 54)
                        if header.status != "" { Media(header.status).frame(width: 20, height: 20) }
                    }
                }
                Rect().frame(width: 120, height: 24).fill(selected == "settings.general" ? .accent : .background).id("general")
            }
            """, libraries: libraries, trust: .app)
        for (theme, late) in [(LoomTheme.light, false), (.light, true), (.dark, false), (.dark, true)] {
            var context = LoomUIContext(theme: theme, localize: { $0 })
            context.libraries = libraries
            let images = FakeImageSource()
            images.prefix = "settingsRoot:avatar:"
            images.synchronous = false
            var players: [String: TestPlayer] = [:]
            let layers: LoomHostedLayerFactory = { element in
                let player = TestPlayer(key: element.style.image)
                players[player.key] = player
                return player
            }
            let app = LoomApplicationPage(id: "header", document: doc, context: context,
                initialState: [:], frame: CGRect(x: 0, y: 0, width: 320, height: 120), images: late ? nil : images,
                layers: late ? nil : layers, trust: .app)
            let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
            app.onFailure = { XCTFail(String(describing: $0)) }
            app.startSources()
            if late {
                host.images = images
                host.hostedLayers = layers
                host.updateNow()
            }
            drain()
            try XCTUnwrap(header)(["avatar": .string(avatar), "status": "", "video": "settingsRootVideo:info:1"])
            drain()
            host.updateNow()
            let video = try XCTUnwrap(players["settingsRootVideo:info:1"])
            XCTAssertNotNil(video.layer.superlayer)
            drain()
            let request = try XCTUnwrap(images.loads.first)
            XCTAssertEqual(request.name, avatar)
            request.update(nil, false)
            XCTAssertEqual(images.live, 1)
            let photo = FakeImageSource.image("photo")
            request.update(photo, true)
            let status = "settingsRootStatus:2:1:4:1:5"
            let unselected = try XCTUnwrap(host.snapshot(id: "general", scale: 2))
            try XCTUnwrap(header)(["avatar": .string(avatar), "video": "settingsRootVideo:info:1", "status": .string(status)])
            try XCTUnwrap(destination)(["screen": "settings.general"])
            drain()
            host.updateNow()
            XCTAssertEqual(app.value(of: "selected"), .string("settings.general"))
            let selected = try XCTUnwrap(host.snapshot(id: "general", scale: 2))
            XCTAssertNotEqual(bytes(unselected), bytes(selected))
            let mark = try XCTUnwrap(players[status])
            XCTAssertNotNil(mark.layer.superlayer)
            XCTAssertNotNil(video.layer.superlayer)
            XCTAssertTrue(shows(photo, in: try XCTUnwrap(host.layer)))
            app.page?.close()
            XCTAssertNil(mark.layer.superlayer)
            XCTAssertNil(video.layer.superlayer)
            XCTAssertEqual(images.cancelled, [avatar])
        }
    }

    func testPageKeepsAnUnresolvedAvatarUntilThePeerAndPhotoArrive() throws {
        let document = try LoomCompiler.compile(#"VStack { Image("peer:1").frame(width: 44, height: 44) }"#)
        let images = FakeImageSource()
        images.synchronous = false
        let app = LoomApplicationPage(id: "peer", document: document, context: context(.light, "peer"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 320, height: 120), images: images, trust: .app)
        app.onFailure = { XCTFail(String(describing: $0)) }
        app.onReady = { self.readyCount += 1 }
        app.startSources()
        drain()
        let load = try XCTUnwrap(images.loads.first)
        XCTAssertEqual(load.size, CGSize(width: 44, height: 44))
        XCTAssertEqual(load.scale, 2)
        load.update(nil, false)
        XCTAssertEqual(images.live, 1)
        XCTAssertEqual(readyCount, 0)
        let initials = FakeImageSource.image("initials"), photo = FakeImageSource.image("photo")
        load.update(initials, false)
        var layers = [try XCTUnwrap(app.platformView.layer)], avatar: CALayer?
        while let layer = layers.popLast() {
            if layer.contents as AnyObject? === initials { avatar = layer }
            layers += layer.sublayers ?? []
        }
        let mounted = try XCTUnwrap(avatar)
        load.update(photo, true)
        XCTAssertTrue(mounted.contents as AnyObject? === photo)
        XCTAssertEqual(readyCount, 1)
        app.page?.close()
        load.update(initials, false)
        XCTAssertFalse(mounted.contents as AnyObject? === initials)
        XCTAssertEqual(images.cancelled, ["peer:1"])
    }

    func testScrollThumbHandsItsFadeToTheLayer() throws {
        let doc = try LoomCompiler.compile(#"ScrollView { List(spacing: 0) { for i in range(60) key i { Rect().fill(.accent).frame(width: 90, height: 40) }.rowHeight(40) } }.fillWidth().fillHeight()"#)
        let app = LoomApplicationPage(id: "scroll", document: doc, context: context(.light, "scroll"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 100, height: 80), trust: .app)
        defer { app.page?.close() }
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        app.startSources()
        host.updateNow()
        let turn = try XCTUnwrap(host.session.pointer([3, 30, 40, 0, -60, 0, 0, true, 0, false, 0, -60, 0, 1],
                                                    window: .zero, flags: 0, time: Date().timeIntervalSince1970))
        XCTAssertTrue(turn.changed)
        host.needsLayout = true
        host.updateNow()
        var layers = [try XCTUnwrap(host.layer)]
        while let layer = layers.popLast() {
            if let fade = layer.animation(forKey: "opacity") as? CAKeyframeAnimation {
                XCTAssertEqual(layer.frame.width, LoomScrollIndicator.style?.width ?? 3)
                XCTAssertGreaterThan(layer.frame.minY, 0)
                XCTAssertEqual(fade.values as? [Double], [1, 0])
                XCTAssertEqual(fade.duration, LoomScrollIndicator.fadeTime(style: LoomScrollIndicator.style))
                XCTAssertEqual(fade.beginTime - layer.convertTime(CACurrentMediaTime(), from: nil), LoomScrollIndicator.holdTime(style: LoomScrollIndicator.style), accuracy: 0.5)
                return
            }
            layers += layer.sublayers ?? []
        }
        XCTFail("Missing scroll thumb")
    }

    func testTheScrollBarOfBothPagesStaysAndThenFadesAlsoAfterASecondScroll() throws {
        let saved = LoomScrollIndicator.style
        defer { LoomScrollIndicator.style = saved }
        LoomScrollIndicator.style = .init(width: 4, radius: 2, inset: 2, day: nil, night: nil, hold: 0.4, fade: 0.6)
        var looks: [[CGFloat]] = []
        let document = try LoomCompiler.compile(#"ScrollView { List(spacing: 0) { for i in range(60) key i { Rect().fill(.accent).frame(width: 90, height: 40) }.rowHeight(40) } }.fillWidth().fillHeight()"#)
        for original in [true, false] {
            let app = LoomApplicationPage(id: "bar", document: document, context: context(.light, original ? nil : "bar"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 200, height: 220), trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            window.orderFrontRegardless()
            app.startSources()
            host.updateNow()
            func scroll() throws -> CFTimeInterval {
                let wheel = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -30, wheel2: 0, wheel3: 0))
                wheel.location = CGPoint(x: -500, y: -500)
                let event = try XCTUnwrap(NSEvent(cgEvent: wheel))
                host.scrollWheel(with: event)
                host.updateNow()
                return CACurrentMediaTime()
            }
            func bar() -> CALayer? {
                var layers = [host.layer].compactMap { $0 }
                while let layer = layers.popLast() {
                    if layer.bounds.width == 4 { return layer }
                    layers += layer.sublayers ?? []
                }
                return nil
            }
            func strength() -> Float {
                RunLoop.current.run(until: Date().addingTimeInterval(0.01))
                return bar()?.presentation()?.opacity ?? 0
            }
            func fades(from start: CFTimeInterval, to level: Float) {
                var shown = strength()
                XCTAssertEqual(shown, 1, "\(original)")
                while shown == 1, CACurrentMediaTime() < start + 3 { shown = strength() }
                XCTAssertGreaterThan(CACurrentMediaTime() - start, 0.35, "\(original)")
                while shown > level, CACurrentMediaTime() < start + 3 { shown = strength() }
                XCTAssertLessThanOrEqual(shown, level, "\(original)")
                XCTAssertLessThan(CACurrentMediaTime() - start, 2, "\(original)")
            }
            let start = try scroll(), shown = try XCTUnwrap(bar())
            looks.append([shown.convert(shown.bounds, to: host.layer)].flatMap { [$0.minX, $0.minY, $0.width, $0.height] } + (try XCTUnwrap(shown.backgroundColor?.components, "\(original)")))
            fades(from: start, to: 0.7)
            fades(from: try scroll(), to: 0)
        }
        for (old, new) in zip(looks[0], looks[1]) { XCTAssertEqual(old, new, accuracy: 0.01, "\(looks)") }
    }

    func testBothPagesMeasureRunsInTheFontOfTheirFirstRun() throws {
        let document = try LoomCompiler.compile("""
            import text
            state size = nil
            on measure(spans, font, width) { size = text.measure(spans, font, width) }
            on size(spans, font, width) { size = text.size(spans, font, width) }
            Rect()
            """)
        func run(_ text: String, _ fields: [String: LoomApp.Value]) -> LoomApp.Value { .record(LoomRecord(fields.merging(["text": .string(text)]) { $1 })) }
        let sources: [[LoomApp.Value]] = [
            [run("Balance", ["size": .int(24)])],
            [run("5", ["size": .int(16), "weight": .string("medium")]), run(" / 100", ["size": .int(14)])],
            [run("", ["size": .int(40)]), run("After nothing", ["font": .record(["size": .int(20), "weight": .string("bold")])])],
            [run("mono", ["mono": .bool(true), "size": .int(18)]), run(" and plain words that wrap", [:])],
            [run("Plain", [:]), run(" then large", ["size": .int(30)])],
            [run("Named", ["name": .string("Georgia"), "size": .int(22)]), run(" and plain", [:])],
            [run("Styled", ["style": .string("title")]), run(" and plain", [:])],
        ]
        let pages = try [true, false].map { original in
            let app = LoomApplicationPage(id: "measure", document: document, context: context(.light, original ? nil : "measure"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.startSources()
            app.platformView.updateNow()
            return app
        }
        defer { pages.forEach { $0.page?.close() } }
        let sessions = try pages.map { app in try XCTUnwrap((app.platformView as? LoomMacPageView)?.session) }
        for (index, spans) in sources.enumerated() {
            for font in [LoomApp.Value.null, .int(13), .record(["size": .int(15), "rendered": .bool(true)])] {
                for event in ["measure", "size"] {
                    for width in [LoomApp.Value.null, .int(90)] {
                        let sizes = sessions.map { session -> [Double] in
                            XCTAssertTrue(session.handle(event, [.list(spans), font, width]))
                            return session.value(of: "size")?.asList?.compactMap(\.asDouble) ?? []
                        }
                        XCTAssertEqual(sizes[0].count, 3)
                        for (old, new) in zip(sizes[0], sizes[1]) { XCTAssertEqual(old, new, accuracy: 0.001, "\(index) \(event) \(font) \(width) \(sizes)") }
                    }
                }
            }
        }
    }

    func testNamedTrackPlaysOnceOnEitherMount() throws {
        let doc = try LoomCompiler.compile(#"Rect().frame(width: 10, height: 10).id("fade").keyframes(opacity: [1, 0], duration: 1)"#)
        for direct in [false, true] {
            let app = LoomApplicationPage(id: "motion", document: doc, context: context(.light, direct ? "motion" : nil),
                initialState: [:], frame: CGRect(x: 0, y: 0, width: 30, height: 30), trust: .app)
            app.startSources()
            app.platformView.updateNow()
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let target = CALayer()
            XCTAssertFalse(app.platformView.playKeyframes(of: "absent", onto: target))
            XCTAssertTrue(app.platformView.playKeyframes(of: "fade", onto: target))
            XCTAssertFalse((target.animationKeys() ?? []).isEmpty)
        }
    }

    func testApplicationPicturesFollowTheSource() throws {
        let doc = try LoomCompiler.compile(#"VStack { Image("peer:1").frame(width: 30, height: 20) }"#)
        for direct in [true, false] {
            let first = FakeImageSource(), next = FakeImageSource()
            first.synchronous = false
            let app = LoomApplicationPage(id: "photos", document: doc, context: context(.light, direct ? "photos" : nil), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 90, height: 90), images: first, trust: .app)
            app.startSources()
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.platformView.updateNow()
            drain()
            let root = try XCTUnwrap(app.platformView.layer)
            let load = try XCTUnwrap(first.loads.last)
            XCTAssertEqual(load.name, "peer:1")
            XCTAssertEqual(load.size, CGSize(width: 30, height: 20))
            if direct { XCTAssertEqual(load.scale, 2) }
            let a = FakeImageSource.image("a"), b = FakeImageSource.image("b")
            load.update(a, false)
            XCTAssertTrue(shows(a, in: root))
            load.update(nil, false)
            load.update(b, true)
            XCTAssertTrue(shows(b, in: root))
            XCTAssertEqual(first.loads.count, 1)
            app.platformView.images = next
            app.platformView.updateNow()
            drain()
            XCTAssertEqual(first.cancelled, ["peer:1"], "direct = \(direct)")
            XCTAssertEqual(next.loads.count, 1)
            load.update(a, false)
            XCTAssertTrue(shows(FakeImageSource.image("peer:1"), in: root))
            app.platformView.images = nil
            app.platformView.updateNow()
            drain()
            XCTAssertEqual(next.cancelled, ["peer:1"], "direct = \(direct)")
        }
    }

    func testPicturesOfTheHostStayAfterTheDocumentIsReplaced() throws {
        let first = try LoomCompiler.compile(#"VStack { Image("peer:1").frame(width: 30, height: 20) }"#)
        let second = try LoomCompiler.compile(#"VStack { Image("peer:1").frame(width: 40, height: 20); Image("peer:2").frame(width: 30, height: 20) }"#)
        for direct in [true, false] {
            let images = FakeImageSource()
            images.synchronous = false
            let app = LoomApplicationPage(id: "photos", document: first, context: context(.light, direct ? "photos" : nil), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 90, height: 90), images: images, trust: .app)
            defer { app.page?.close() }
            app.onFailure = { XCTFail("\($0)") }
            app.startSources()
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.platformView.updateNow()
            drain()
            XCTAssertEqual(images.loads.map(\.name), ["peer:1"], "direct = \(direct)")
            app.reload(context: context(.light, direct ? "photos" : nil), document: second)
            app.platformView.updateNow()
            drain()
            let added = try XCTUnwrap(images.loads.last { $0.name == "peer:2" }, "direct = \(direct)")
            let kept = try XCTUnwrap(images.loads.last { $0.name == "peer:1" })
            XCTAssertEqual(kept.size, CGSize(width: 40, height: 20), "direct = \(direct)")
            let root = try XCTUnwrap(app.platformView.layer)
            for load in [kept, added] {
                let picture = FakeImageSource.image(load.name)
                load.update(picture, false)
                XCTAssertTrue(shows(picture, in: root), "\(load.name), direct = \(direct)")
            }
        }
    }

    func testProvidedPicturesLookLikeTheOriginalPageInEveryMode() throws {
        let doc = try LoomCompiler.compile("""
            HStack(spacing: 4) {
                Image("peer:plain").frame(width: 30, height: 30)
                for mode in ["fit", "fill", "center", "stretch"] { Image("peer:\\(mode)").contentMode(mode).frame(width: 30, height: 30).id(mode) }
                Image("peer:tint").tint(.accent).frame(width: 30, height: 30)
                Image("peer:gray").tint(.accent).contentMode("fill").frame(width: 30, height: 20).cornerRadius(6)
            }
            """)
        let red: [UInt8] = [0, 0, 255, 255], blue: [UInt8] = [255, 0, 0, 255]
        let row = Array(repeatElement(red, count: 20).joined()) + Array(repeatElement(blue, count: 20).joined())
        let wide = try XCTUnwrap(LoomBitmap.image(Array(repeatElement(row, count: 10).joined()), width: 40, height: 10, bytesPerRow: 160, space: LoomRasterSpace.sRGB))
        var images = FakeImageSource()
        try assertBothPagesDrawAlike("pictures", doc, CGRect(x: 0, y: 0, width: 260, height: 60), images: {
            images = FakeImageSource()
            images.synchronous = false
            return images
        }) { app in
            app.platformView.updateNow()
            self.drain()
            XCTAssertEqual(images.loads.count, 7)
            images.loads.forEach { $0.update(wide, false) }
            let image = try XCTUnwrap(LoomLayerSnapshot.image(of: try XCTUnwrap(app.platformView.layer), native: (2, LoomRasterSpace.sRGB)))
            return [try XCTUnwrap(image.dataProvider?.data as Data?)]
        }
    }

    func testDirectPageTakesFocusOnlyWhenTheDocumentAcceptsIt() throws {
        for accepts in [true, false] {
            let document = try LoomCompiler.compile("""
                \(accepts ? "" : "meta acceptsFocus = false")
                state presses = 0
                state query = ""
                VStack(spacing: 0) {
                    Rect().fill(.accent).frame(width: 200, height: 40).onTap { presses += 1 }
                    TextField("Search", text: $query).id("search").frame(width: 200, height: 40)
                }
                """)
            let app = LoomApplicationPage(id: "controls", document: document, context: context(.light, "controls"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app)
            let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
            let window = self.window(host.frame, host)
            window.makeFirstResponder(nil)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.layoutSubtreeIfNeeded()
            func click(_ id: String) throws {
                let rect = host.convert(try XCTUnwrap(host.pageRect(id: id, skipHidden: true) ?? CGRect(x: 0, y: 0, width: 200, height: 40)), to: nil)
                for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                    let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: CGPoint(x: rect.midX, y: rect.midY), modifierFlags: [], timestamp: 1,
                                                                 windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
                    if type == .leftMouseDown { host.mouseDown(with: event) } else { host.mouseUp(with: event) }
                }
                host.layoutSubtreeIfNeeded()
            }
            try click("")
            XCTAssertEqual(app.value(of: "presses"), .int(1))
            XCTAssertEqual(window.firstResponder === host, accepts)
            XCTAssertEqual(host.acceptsFirstResponder, accepts)
            try click("search")
            XCTAssertTrue(window.firstResponder === host)
            host.insertText("a", replacementRange: NSRange(location: NSNotFound, length: 0))
            XCTAssertEqual(app.value(of: "query"), .string("a"))
        }
    }

    func testDirectPageWearsTheTokensOfTheDocument() throws {
        let doc = try LoomCompiler.compile("""
            meta tokens = ["accent": "#ff0000"]
            meta tokensState = "shades"
            state shades = [:]
            HStack(spacing: 4) {
                Image("star.fill").foreground(.accent).frame(width: 30, height: 30)
                Rect().fill(.accent).frame(width: 30, height: 30)
                Text("Round and round").foreground(.accent).frame(width: 90, height: 30).alongPath(rect: [2, 2, 86, 26], speed: 0)
            }
            """)
        try assertBothPagesDrawAlike("tokens", doc, CGRect(x: 0, y: 0, width: 200, height: 40)) { app in
            let shown = try [LoomApp.Value.record([:]), ["accent": "#00ff00"]].map { shades in
                app.set(["shades": shades])
                return try self.pixels(app)
            }
            XCTAssertNotEqual(shown[0], shown[1])
            return shown
        }
    }

    func testAPaneOfGlassStaysWhenThePageChangesAroundIt() throws {
        let document = try LoomCompiler.compile("""
            state rows = ["Ada", "Alan"]
            VStack(alignment: .leading, spacing: 0) {
                for row in rows key row { Text(row) }
                Text("\\(count(rows)) names").frame(width: 100, height: 30 + 10 * count(rows)).glass(radius: 14)
            }
            """)
        let app = LoomApplicationPage(id: "pane", document: document, context: context(.light, nil), initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 120), trust: .app)
        defer { app.page?.close() }
        app.startSources()
        func pane() throws -> LoomLayer {
            app.platformView.updateNow()
            var open = [try XCTUnwrap(app.platformView.layer)], found: [LoomLayer] = []
            while let layer = open.popLast() {
                if let pane = layer as? LoomLayer { found.append(pane) }
                open += layer.sublayers ?? []
            }
            XCTAssertEqual(found.count, 1)
            return try XCTUnwrap(found.first)
        }
        let first = try pane()
        XCTAssertEqual(first.bounds.height, 50)
        app.set(["rows": ["Ada", "Alan", "Grace"]])
        let second = try pane()
        XCTAssertTrue(second === first)
        XCTAssertEqual(second.bounds.height, 60)
    }

    func testDirectPageDrawsTheDigitsOfACounterWhereTheOriginalPageDoes() throws {
        let document = try LoomCompiler.compile(##"Text("1:07 of 11:48").font(size: 12).fontWeight(.medium).kerning(0.3).color("#ff0000").counter(reversed: true).padding(h: 8)"##)
        try assertBothPagesDrawAlike("counter", document, CGRect(x: 0, y: 0, width: 200, height: 24))
    }

    func testDirectPageDrawsEverySpanWhereTheOriginalPageDoes() throws {
        let texts = [
            ##"Text { Span("  +5 ").badge(.accent).color(.accentText).size(11).weight("bold"); Span("  Counts 20%") }.font(size: 13)"##,
            ##"Text { Span("Marked").background("#ffcc00"); Span(" words") }"##,
            ##"Text { Span("Pill").pill("#ffcc00"); Span(" words") }"##,
            ##"Text(spans: [["text": "Quoted", "quote": ["color": "#ff0000"]]])"##,
            ##"Text(spans: [["text": "Star "], ["text": " ", "image": "star.fill"], ["text": " here"]])"##,
            ##"Text(spans: [["text": "Seen "], ["text": "hidden", "spoiler": true]])"##,
            ##"Text(spans: [["text": "Struck", "strike": true], ["text": " "], ["text": "under", "underline": true]])"##,
            ##"Text { Span("Bold ").weight("bold"); Span("mono ").mono(); Span("red").color("#ff0000").size(15) }.hoverColor(.accent)"##,
            ##"Text("Heavy").fontWeight(.bold).hoverColor(.accent)"##,
            ##"Text(spans: [["text": "12", "weight": "bold"]]).counter()"##,
            ##"Text("34").markdown().counter()"##,
            ##"Text("Mono 1111 words").monospaced()"##,
            ##"Text("11:11 to 08:08").monospaced("digits")"##,
            ##"Text("Starts later").firstLineIndent(20)"##,
            ##"Text("169 open").fontFeatures(["cv09", "ss01"])"##,
            ##"Text { Span("שלום ").weight("bold"); Span("עולם").link("t.me") }"##,
        ]
        let rows = texts.map { "HStack { \($0) }.frame(height: 24)" }.joined(separator: "\n")
        let document = try LoomCompiler.compile("VStack(alignment: .leading, spacing: 0) { \(rows) }.fillWidth().padding(h: 8)")
        for (theme, isMirrored) in [(LoomTheme.light, false), (.dark, true)] {
            let ink = try [true, false].map { original in
                let app = LoomApplicationPage(id: "spans", document: document, context: context(theme, original ? nil : "spans"), initialState: [:],
                                              frame: CGRect(x: 0, y: 0, width: 200, height: 24 * texts.count), trust: .app)
                defer { app.page?.close() }
                XCTAssertTrue(app.platformView is LoomMacPageView)
                app.startSources()
                try app.page?.update(.init(direction: isMirrored ? .rightToLeft : .leftToRight))
                let bytes = [UInt8](try pixels(app))
                return (0 ..< texts.count).map { row in
                    let columns = (0 ..< 400).filter { x in (0 ..< 48).contains { y in
                        let at = ((row * 48 + y) * 400 + x) * 4
                        return (0 ..< 3).contains { abs(Int(bytes[at + $0]) - Int(bytes[$0])) > 60 }
                    } }
                    return [columns.first ?? -99, columns.last ?? -99]
                }
            }
            for (row, (old, new)) in zip(ink[0], ink[1]).enumerated() {
                XCTAssertGreaterThan(old[1], old[0])
                for (a, b) in zip(old, new) { XCTAssertEqual(a, b, accuracy: 2, "\(texts[texts.count - 1 - row]) \(isMirrored)") }
            }
        }
    }

    func testEscapeTakesTheKeyboardFocusAwayAsOnTheOriginalPage() throws {
        let document = try LoomCompiler.compile("""
            HStack(spacing: 20) {
                Rect().fill("#3388ff").frame(width: 40, height: 30).id("first").accessibility("First", role: "button").onTap { }
                Rect().fill("#ff8833").frame(width: 40, height: 30).id("second").accessibility("Second", role: "button").onTap { }
            }.frame(width: 160, height: 80).background(.background)
            """)
        let frame = CGRect(x: 0, y: 0, width: 160, height: 80)
        try assertBothPagesDrawAlike("escape-focus", document, frame) { app in
            let window = self.window(frame, app.platformView)
            defer { window.close() }
            window.makeFirstResponder(app.platformView)
            func key(_ code: UInt16, _ letter: String) throws -> Data {
                app.platformView.keyDown(with: try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                                                                             context: nil, characters: letter, charactersIgnoringModifiers: letter, isARepeat: false, keyCode: code)))
                return try self.pixels(app)
            }
            let plain = try self.pixels(app), focused = try key(48, "\t"), left = try key(53, "\u{1b}")
            XCTAssertNotEqual(plain, focused)
            XCTAssertEqual(plain, left)
            return [plain, focused, left]
        }
    }

    func testACounterAndAWrappedTextStandOnTheLinesOfTheOriginalPage() throws {
        let counters = (8 ... 20).flatMap { size in ["20%", "Explicit", "Café 2.3%"].map { #"Text("\#($0)").font(size: \#(size), weight: .medium).lineLimit(1).counter()"# } }
        let wrapped = [11, 13, 15].map { #"Text("one two three four five six seven").font(size: \#($0)).frame(width: 120)"# }
        for text in counters + wrapped {
            let document = try LoomCompiler.compile("VStack(alignment: .leading) { \(text).margin(top: 0.5) }.frame(width: 180, height: 80)")
            try assertBothPagesDrawAlike("lines", document, CGRect(x: 0, y: 0, width: 180, height: 80))
        }
    }

    func testTextsOfTheAppLookAndActTheSameOnBothPages() throws {
        let words = "Ping @alex about hidden 🤡 words", font = NSFont.systemFont(ofSize: 13)
        let string = NSMutableAttributedString(string: words, attributes: [.font: font, .foregroundColor: NSColor.systemRed])
        string.addAttribute(.foregroundColor, value: NSColor.systemGreen, range: NSRange(location: 5, length: 5))
        let line = CTLineCreateWithAttributedString(string)
        func rect(_ range: NSRange) -> CGRect {
            let start = CTLineGetOffsetForStringIndex(line, range.location, nil)
            return CGRect(x: start, y: 0, width: CTLineGetOffsetForStringIndex(line, NSMaxRange(range), nil) - start, height: 16)
        }
        var shown = 0
        let hidden = NSRange(location: 17, length: 6), clown = NSRange(location: 24, length: 2)
        let layout = try XCTUnwrap(LoomHostTextLayout(lines: [line], origins: [CGPoint(x: 0, y: 12)], size: CGSize(width: 220, height: 16), lineHeight: 16,
            string: string, paletteIdentity: 0, supported: true, links: [(NSRange(location: 0, length: 4), "ping")], backgroundFills: [(CGRect(x: 0, y: 14, width: 30, height: 2), NSColor.systemBlue.cgColor)],
            spoilers: [(hidden, rect(hidden))], emojis: [(clown, "clown", rect(clown))], onSpoilerReveal: { shown += 1 })).withFixedColors()
            .withActions([LoomHostTextAction(range: NSRange(location: 5, length: 5), id: "mention", payload: .int(42))])
        let document = try LoomCompiler.compile("""
            state body = []
            state link = ""
            state acted = ""
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Rect().frame(width: 10, height: 100)
                    Text(spans: body).selectable().id("body")
                    Rect().frame(width: 10, height: 300)
                }.padding(h: 12)
            }.fillWidth().fillHeight()
            .onTextAction { acted = acted + phase + id + " " }
            .onLink { link = url }
            """)
        for (theme, isMirrored) in [(LoomTheme.light, false), (.dark, true)] {
            var pictures: [Data] = [], later: [Data] = [], reports: [[LoomApp.Value?]] = []
            for original in [true, false] {
                shown = 0
                let registry = LoomHostText(limit: 2)
                let body = LoomApp.Value.list([LoomHostText.span(id: "body", generation: registry.register("body", layout), text: words)])
                let app = LoomApplicationPage(id: "host", document: document, context: context(theme, original ? nil : "host"), initialState: ["body": body],
                                              frame: CGRect(x: 0, y: 0, width: 300, height: 120), trust: .app, hostTextRegistry: registry)
                let host = try XCTUnwrap(app.platformView), root = MenuParent(frame: host.frame)
                root.addSubview(host)
                let window = self.window(host.frame, root)
                defer { app.page?.close(); window.close() }
                XCTAssertTrue(app.platformView is LoomMacPageView)
                app.startSources()
                try app.page?.update(.init(direction: isMirrored ? .rightToLeft : .leftToRight))
                XCTAssertTrue(host.reveal(id: "body", animated: false, flash: false))
                pictures.append(try pixels(app))
                let frame = try XCTUnwrap(host.pageRect(id: "body", skipHidden: true))
                func mouse(_ type: NSEvent.EventType, _ range: NSRange, clicks: Int = 1) throws -> NSEvent {
                    let place = host.convert(CGPoint(x: frame.minX + rect(range).midX, y: frame.midY), to: nil)
                    return try XCTUnwrap(NSEvent.mouseEvent(with: type, location: place, modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber,
                                                            context: nil, eventNumber: 1, clickCount: clicks, pressure: 1))
                }
                func click(_ range: NSRange, clicks: Int = 1) throws {
                    host.mouseDown(with: try mouse(.leftMouseDown, range, clicks: clicks))
                    host.mouseUp(with: try mouse(.leftMouseUp, range, clicks: clicks))
                    host.updateNow()
                }
                try click(NSRange(location: 0, length: 4))
                try click(NSRange(location: 5, length: 5))
                host.rightMouseDown(with: try mouse(.rightMouseDown, NSRange(location: 5, length: 5)))
                host.updateNow()
                XCTAssertEqual(root.clicks, 0, "\(original)")
                try click(hidden)
                XCTAssertEqual(shown, 1, "\(original)")
                try click(NSRange(location: 11, length: 5), clicks: 2)
                XCTAssertEqual(host.selectedPageText?.text, "about", "\(original)")
                reports.append([app.value(of: "link"), app.value(of: "acted")])
                if !original {
                    var spoken = host.accessibilityChildren() as? [LoomAccessibilityElement] ?? []
                    var at = 0
                    while at < spoken.count { spoken += spoken[at].accessibilityChildren() as? [LoomAccessibilityElement] ?? []; at += 1 }
                    XCTAssertEqual(spoken.filter { $0.accessibilityRole() == .link }.map { $0.accessibilityLabel() }, ["Ping"], "\(spoken.map { $0.accessibilityLabel() ?? "" })")
                    app.set(["link": ""])
                    host.updateNow()
                    XCTAssertEqual(spoken.first { $0.accessibilityRole() == .link }?.accessibilityPerformPress(), true)
                    XCTAssertEqual(app.value(of: "link"), .string("ping"))
                }
                let next = try XCTUnwrap(TextSystem.shapeSpans("Another text", font: FontSpec(size: 15), color: .token("accent"), theme: .light, maxWidth: 200)).withFixedColors()
                app.set(["body": .list([LoomHostText.span(id: "body", generation: registry.register("body", next), text: "Another text")])])
                later.append(try pixels(app))
            }
            XCTAssertEqual(reports[0], [.string("ping"), .string("tapmention menumention revealspoiler ")])
            XCTAssertEqual(reports[0], reports[1])
            XCTAssertNotEqual(pictures[0], later[0])
            XCTAssertEqual(later[0], later[1])
            XCTAssertTrue(pictures[0].contains { $0 != pictures[0][0] })
            XCTAssertEqual(pictures[0], pictures[1])
        }
    }

    func testBothPagesMarkASelectionInOneRoundedShape() throws {
        final class Front: NSWindow {
            var key = true
            override var isKeyWindow: Bool { key }
        }
        let document = try LoomCompiler.compile("""
            VStack(alignment: .leading, spacing: 0) {
                Text("Several plain words that take more than one line of this narrow page").font(size: 15).selectable().id("body").frame(width: 160)
            }.padding(12)
            """)
        for theme in [LoomTheme.light, .dark] {
            var pictures: [[Data]] = [], marked: [String?] = []
            for original in [true, false] {
                let app = LoomApplicationPage(id: "marks", document: document, context: context(theme, original ? nil : "marks"), initialState: [:],
                                              frame: CGRect(x: 0, y: 0, width: 200, height: 120), trust: .app)
                let host = try XCTUnwrap(app.platformView)
                let window = Front(contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: true)
                window.isReleasedWhenClosed = false
                window.contentView = host
                defer { app.page?.close(); window.close() }
                app.startSources()
                let plain = try pixels(app), frame = try XCTUnwrap(host.pageRect(id: "body", skipHidden: true))
                func mouse(_ type: NSEvent.EventType, _ at: CGPoint) throws -> NSEvent {
                    try XCTUnwrap(NSEvent.mouseEvent(with: type, location: host.convert(at, to: nil), modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber,
                                                     context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
                }
                let start = CGPoint(x: frame.minX + 60, y: frame.minY + 8), end = CGPoint(x: frame.minX + 90, y: frame.minY + 44)
                host.mouseDown(with: try mouse(.leftMouseDown, start))
                host.mouseDragged(with: try mouse(.leftMouseDragged, end))
                host.mouseUp(with: try mouse(.leftMouseUp, end))
                marked.append(host.selectedPageText?.text)
                let front = try pixels(app)
                window.key = false
                NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: window)
                let behind = try pixels(app)
                XCTAssertEqual(Set([plain, front, behind]).count, 3, "\(original)")
                window.key = true
                NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: window)
                XCTAssertEqual(try pixels(app), front, "\(original)")
                pictures.append([plain, front, behind])
            }
            XCTAssertNotNil(marked[0])
            XCTAssertEqual(marked[0], marked[1])
            for (old, new) in zip(pictures[0], pictures[1]) {
                XCTAssertEqual(old.count, new.count)
                XCTAssertLessThan(zip(old, new).filter { abs(Int($0) - Int($1)) > 1 }.count, 100)
                XCTAssertLessThan(zip(old, new).reduce(into: 0) { $0 = max($0, abs(Int($1.0) - Int($1.1))) }, 20)
            }
        }
    }

    func testBothPagesTurnByAWheelOfTheHost() throws {
        let document = try LoomCompiler.compile("""
            state page = 0
            state turns = 0
            Pager(selection: page) { Rect().fill(.accent) Rect().fill(.separator) }.onChange { page = newValue turns = turns + 1 }.frame(width: 100, height: 100).id("pager")
            """)
        let plain = try LoomCompiler.compile("Rect().fill(.accent).frame(width: 100, height: 100)")
        let toNext: CGFloat = LoomPlatformView.isScrollInverted ? -1 : 1
        func wheel(_ dx: CGFloat, _ phase: NSEvent.Phase) -> NSEvent { HostWheel(dx * toNext, phase) }
        var reports: [[Bool]] = []
        for original in [true, false] {
            func page(_ document: Document) throws -> LoomApplicationPage {
                let app = LoomApplicationPage(id: "pages", document: document, context: context(.light, original ? nil : "pages"), initialState: [:],
                                              frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
                app.startSources()
                app.platformView.updateNow()
                return app
            }
            let app = try page(document), empty = try page(plain)
            defer { app.page?.close(); empty.page?.close() }
            let host = try XCTUnwrap(app.platformView)
            var taken: [Bool] = []
            for event in [wheel(0, .began), wheel(30, .changed), wheel(40, .changed), wheel(0, .ended)] { taken.append(host.pagerWheel(event)) }
            XCTAssertEqual(app.value(of: "page"), .int(1), "\(original)")
            XCTAssertEqual(app.value(of: "turns"), .int(1), "\(original)")
            for event in [wheel(0, .began), wheel(-30, .changed), wheel(-40, .changed), wheel(0, .ended)] { taken.append(host.pagerWheel(event)) }
            XCTAssertEqual(app.value(of: "page"), .int(0), "\(original)")
            for event in [wheel(0, .began), wheel(30, .changed)] { taken.append(empty.platformView.pagerWheel(event)) }
            reports.append(taken)
        }
        XCTAssertEqual(reports[0], [false, true, true, false, false, true, true, false, false, false])
        XCTAssertEqual(reports[0], reports[1])
    }

    func testBothPagesNameThePressedRowAndFollowItsPlace() throws {
        let document = try LoomCompiler.compile("""
            state gap = 0
            VStack(spacing: 0) {
                Rect().fill(.surface).frame(width: 200, height: gap)
                for row in [0, 1, 2] key row {
                    Rect().fill(.accent).frame(width: 200, height: 40).id("row").onTap { gap = 20 emit("open", row) }
                }
            }.frame(width: 200, height: 160, alignment: .top)
            """)
        for original in [true, false] {
            let app = LoomApplicationPage(id: "rows", document: document, context: context(.light, original ? nil : "rows"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 200, height: 160), trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            var opened: String?, place: (() -> CGRect?)?
            app.onEvent = { _, _ in opened = host.openingID; place = opened.flatMap(host.popoverLocation) }
            app.startSources()
            host.updateNow()
            XCTAssertNil(host.openingID)
            for (type, press) in [(NSEvent.EventType.leftMouseDown, host.mouseDown), (.leftMouseUp, host.mouseUp)] {
                press(try XCTUnwrap(NSEvent.mouseEvent(with: type, location: host.convert(CGPoint(x: 100, y: 60), to: nil), modifierFlags: [], timestamp: 1,
                                                       windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)))
            }
            host.updateNow()
            XCTAssertEqual(opened, "row", "\(original)")
            XCTAssertEqual(place?(), CGRect(x: 0, y: 70, width: 200, height: 40), "\(original)")
            XCTAssertNil(host.openingID)
        }
    }

    func testBothPagesScrollWhereTheirDocumentAsks() throws {
        let document = try LoomCompiler.compile("""
            import scroll
            state open = false
            state early = ""
            on early(v) { scroll.to(v, "top", false) }
            on go(id) { open = true  scroll.to(id, "top", false, 7) }
            on down() { scroll.by("list", 40, false) }
            on top() { scroll.to("list", "top", false) }
            on offset() { scroll.toOffset("list", 300, false) }
            ScrollView {
                VStack(spacing: 0) {
                    for row in range(0, 60) key row { Rect(.accent).frame(height: open && row < 10 ? 60 : 30).id("row_\\(row)") }
                }
            }.id("list").fillWidth().fillHeight()
            """)
        for original in [true, false] {
            let app = LoomApplicationPage(id: "scroll", document: document, context: context(.light, original ? nil : "scroll"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 220, height: 200), trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.startSources()
            func top(_ name: String, _ arguments: [LoomApp.Value] = []) throws -> CGFloat {
                XCTAssertTrue(app.handle(name, arguments), name)
                drain()
                host.updateNow()
                return try XCTUnwrap(host.pageScroll).scrollOffset.y
            }
            XCTAssertEqual(try top("early", ["row_20"]), 600, "\(original)")
            XCTAssertEqual(try top("go", ["row_20"]), 907, "\(original)")
            XCTAssertEqual(try top("down"), 947, "\(original)")
            XCTAssertEqual(try top("offset"), 300, "\(original)")
            XCTAssertEqual(try top("top"), 0, "\(original)")
        }
    }

    func testHostedViewsAndChildDocumentsFollowAPlainFadeOfBothPages() throws {
        let document = try LoomCompiler.compile("""
            state faded = false
            state moved = false
            VStack {
                Rect(.accent).frame(width: moved ? 20 : 10, height: 10)
                VStack {
                    Media("card").frame(width: 100, height: 40).id("card")
                    Media("own").frame(width: 100, height: 40).id("own")
                    Media("still").frame(width: 100, height: 40).id("still")
                }.opacity(0.5)
            }.fillWidth().fillHeight().opacity(faded ? 0 : 1).animation(duration: 0.3, curve: "easeOut")
            """)
        for original in [true, false] {
            var made: [String: PageSlot] = [:]
            let app = LoomApplicationPage(id: "fade", document: document, context: context(.light, original ? nil : "fade"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 220, height: 200), media: { element, _ in
                let slot = PageSlot(fades: element.style.image == "own")
                made[element.style.image] = slot
                return slot
            }, trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let child = LoomChildDocument(document: try LoomCompiler.compile("Rect(.accent).fillWidth().fillHeight().id(\"inside\")"))
            child.followsAncestorOpacity = true
            host.childDocuments["card"] = child
            app.startSources()
            host.updateNow()
            let card = try XCTUnwrap(host.subviews.first { !$0.isHidden && $0 !== made["own"]?.view && $0 !== made["still"]?.view && $0.subviews.contains { $0 is any LoomPageView } }, "\(original)")
            let followers = try [card, XCTUnwrap(made["own"]?.view)].map { try XCTUnwrap($0.layer) }, still = try XCTUnwrap(made["still"]?.view.layer)
            func fades(_ layer: CALayer) -> [CAAnimation] {
                (layer.animationKeys() ?? []).filter { $0.hasPrefix(LoomNativeFollow.keyPrefix + "opacity") }.compactMap(layer.animation(forKey:))
            }
            for layer in followers {
                XCTAssertEqual(layer.opacity, 0.5, accuracy: 0.001, "\(original)")
                XCTAssertTrue(fades(layer).isEmpty)
            }
            app.set(["faded": true])
            host.updateNow()
            for layer in followers {
                XCTAssertEqual(layer.opacity, 0, accuracy: 0.001, "\(original)")
                XCTAssertEqual(fades(layer).count, 1, "\(original)")
                XCTAssertEqual(fades(layer).first?.duration ?? 0, 0.3, accuracy: 0.001, "\(original)")
            }
            app.set(["moved": true])
            host.updateNow()
            for layer in followers { XCTAssertEqual(layer.opacity, 0, accuracy: 0.001, "\(original)") }
            XCTAssertEqual(still.opacity, 1)
            XCTAssertTrue(fades(still).isEmpty)
        }
    }

    func testBothPagesTakeAChangedDocumentAndKeepTheirPlace() throws {
        func document(_ version: Int, _ gap: Int) throws -> Document {
            try LoomCompiler.compile("""
                state count = 1
                state draft = ""
                state fresh = \(version)
                on add() { count += \(version) }
                on show() { emit("version", \(version)) }
                VStack(spacing: 0) {
                    Rect().frame(width: 220, height: \(gap)).tooltip("tip \(version)").accessibility("part \(version)").id("gap")
                    Media("inner").id("inner").frame(width: 220, height: 30)
                    TextField("Draft", text: $draft).id("draft").frame(width: 200, height: 24)
                    ScrollView(.horizontal) { Rect(.accent).frame(width: 900, height: 10) }.id("strip").frame(width: 220, height: 10)
                    ScrollView {
                        List(spacing: 0) { for row in range(0, 200) key row { Rect(.accent).frame(height: 30).id("row_\\(row)") } }
                    }.id("list").fillWidth().fillHeight()
                }
                """)
        }
        let first = try document(1, 10), second = try document(2, 40)
        for original in [true, false] {
            let inner = LoomApplicationPage(id: nil, document: try LoomCompiler.compile("state open = false\nRect(.accent).fillWidth().fillHeight()"),
                                            context: context(.light, original ? nil : "embedded"), initialState: [:], frame: .zero, trust: .app)
            defer { inner.page?.close() }
            let app = LoomApplicationPage(id: "reload", document: first, context: context(.light, original ? nil : "reload"), initialState: ["count": 5],
                                          frame: CGRect(x: 0, y: 0, width: 220, height: 300), media: { _, _ in PageSlot(inner.platformView) }, trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            app.onFailure = { XCTFail("\($0)") }
            var versions: [LoomApp.Value] = []
            app.onEvent = { name, arguments in if name == "version" { versions += arguments } }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.startSources()
            host.updateNow()
            XCTAssertTrue(app.handle("add"))
            app.set(["draft": "hello there"])
            host.scrollRows(in: "strip", to: 120, animated: false)
            host.scrollRows(in: "list", to: 1215, animated: false)
            host.updateNow()
            XCTAssertTrue(host.focusField(id: "draft", selectAll: true))
            host.updateNow()
            let row = try XCTUnwrap(host.pageRect(id: "row_41")), strip = LoomPageScroll(host.rowSession?.handle, named: "strip")?.scrollOffset.x
            XCTAssertEqual(host.pageScroll?.scrollOffset.y, 1215, "\(original)")

            func tips() -> [LoomTooltipRegion] {
                RunLoop.current.run(until: Date().addingTimeInterval(0.25))
                return (host as? LoomMacPageView)?.tooltips?.regions ?? []
            }
            func parts() -> [String] { (host.accessibilityChildren() ?? []).compactMap { ($0 as? NSAccessibilityElement)?.accessibilityLabel() }.filter { $0.hasPrefix("part") } }
            XCTAssertEqual(tips().map(\.text), ["tip 1"], "\(original)")
            XCTAssertEqual(parts(), ["part 1"], "\(original)")

            app.reload(context: context(.light, original ? nil : "reload"), document: second)
            XCTAssertTrue(app.platformView === host)
            XCTAssertEqual(tips().map(\.text), ["tip 2"], "\(original)")
            XCTAssertEqual(tips().first?.rect, host.pageRect(id: "gap"), "\(original)")
            XCTAssertEqual(parts(), ["part 2"], "\(original)")
            XCTAssertEqual(host.pageRect(id: "gap")?.height, 40, "\(original)")
            if !original {
                XCTAssertEqual(host.pageScroll?.scrollOffset.y, 1215)
                XCTAssertEqual(host.pageRect(id: "row_41"), row.offsetBy(dx: 0, dy: 30))
            }
            XCTAssertEqual(LoomPageScroll(host.rowSession?.handle, named: "strip")?.scrollOffset.x, strip, "\(original)")
            XCTAssertEqual(app.value(of: "count"), 6, "\(original)")
            XCTAssertEqual(app.value(of: "fresh"), 2, "\(original)")
            XCTAssertEqual(app.value(of: "draft"), "hello there", "\(original)")
            XCTAssertEqual(host.focusedFieldId, "draft", "\(original)")
            XCTAssertTrue(inner.platformView.superview?.superview === host, "\(original)")
            if let page = host as? LoomMacPageView {
                XCTAssertTrue(window.firstResponder === page)
                XCTAssertEqual(page.selectedRange(), NSRange(location: 0, length: 11))
                page.insertText("bye", replacementRange: NSRange(location: NSNotFound, length: 0))
                XCTAssertEqual(app.value(of: "draft"), "bye")
            }
            XCTAssertTrue(app.handle("add") && app.handle("show"))
            XCTAssertEqual(app.value(of: "count"), 8, "\(original)")
            XCTAssertEqual(versions, [2], "\(original)")

            inner.set(["open": true])
            inner.reload(context: context(.light, original ? nil : "embedded"), document: try LoomCompiler.compile("state open = false\nstate next = 3\nRect(.accent).fillWidth().fillHeight()"))
            XCTAssertEqual(inner.value(of: "open"), true, "\(original)")
            XCTAssertEqual(inner.value(of: "next"), 3, "\(original)")
        }
    }

    func testBothPagesFindTheSameTextsAndMarkThemInTheSamePlace() throws {
        let document = try LoomCompiler.compile("""
            state title = "needle"
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text(title).padding(h: 9, v: 4).id("title")
                    List(spacing: 6) {
                        for row in range(0, 90) key row {
                            Text(row % 3 == 0 ? "Row \\(row) hides a **Needle** and one more needle at the end" : "Row \\(row) is plain").markdown().padding(h: 12)
                        }
                    }
                }
            }.fillWidth().fillHeight()
            """)
        for theme in [LoomTheme.light, .dark] {
            var offsets: [CGFloat] = [], inks: [[CGRect]] = []
            for original in [true, false] {
                let app = LoomApplicationPage(id: "find", document: document, context: context(theme, original ? nil : "find"), initialState: [:],
                                              frame: CGRect(x: 0, y: 0, width: 220, height: 200), trust: .app)
                let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
                defer { app.page?.close(); window.close() }
                XCTAssertTrue(app.platformView is LoomMacPageView)
                app.startSources()
                let before = try pixels(app)
                var results: [[String: LoomApp.Value]] = []
                func settle(_ count: Int) { for _ in 0 ..< 200 where results.count < count { drain() } }
                let finder = LoomPageFinder(projection: LoomTextFindProjection())
                finder.onResult = { results.append($0) }
                finder.find("needle", in: host)
                settle(2)
                XCTAssertEqual(results.last, ["status": "complete", "count": 60, "kept": .null], "\(original)")
                finder.select(41)
                XCTAssertTrue(host.isDescendant(of: try XCTUnwrap(window.contentView)))
                offsets.append(try XCTUnwrap(LoomPageScroll(host.rowSession?.handle)).scrollOffset.y)
                let marked = [UInt8](try pixels(app))
                func marks() throws -> [CGRect] {
                    var found: [CGRect] = [], layers = [try XCTUnwrap(host.layer)]
                    while let layer = layers.popLast() {
                        if let color = layer.backgroundColor ?? (layer as? CAShapeLayer)?.fillColor, [0.18, 0.4].contains(where: { abs($0 - color.alpha) < 0.001 }) {
                            found.append(layer.convert(layer.bounds, to: host.layer))
                        }
                        layers += layer.sublayers ?? []
                    }
                    return found.sorted { ($0.minY, $0.minX) < ($1.minY, $1.minX) }
                }
                inks.append(try marks())
                XCTAssertGreaterThan(inks.last?.count ?? 0, 3)
                XCTAssertNotEqual(marked, [UInt8](before))
                app.set(["title": "other"])
                settle(3)
                drain()
                finder.find("", in: host)
                host.updateNow()
                XCTAssertEqual(try marks(), [])
                finder.find("nowhere", in: host)
                results = []
                settle(2)
                XCTAssertEqual(results.last?["count"], 0)
                finder.close()
            }
            XCTAssertGreaterThan(offsets[0], 1000)
            XCTAssertEqual(offsets[0], offsets[1], accuracy: 0.5)
            XCTAssertEqual(inks[0].count, inks[1].count)
            for (old, new) in zip(inks[0], inks[1]) { XCTAssertEqual(old, new) }
        }
    }

    func testBothPagesGiveThePictureOfOneElementWithoutWhatLiesBehindIt() throws {
        let document = try LoomCompiler.compile("""
            ZStack {
                Rect().fill("#ff0000").frame(width: 80, height: 30)
                ZStack {
                    HStack(spacing: 4) { Text("Ink").font(size: 13); Rect().fill("#00ff00").frame(width: 10, height: 10) }.frame(width: 60, height: 20).id("ink")
                }.opacity(0.002)
                Text("Words").font(size: 13).id("words")
                ZStack { Text(spans: [["text": "Words"]]).font(size: 13).id("wave") }.mask("shimmer").offset(y: 20)
            }.fillWidth().fillHeight()
            """)
        var pictures: [[NSBitmapImageRep]] = []
        for original in [true, false] {
            let app = LoomApplicationPage(id: "artwork", document: document, context: context(.light, original ? nil : "artwork"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 100, height: 60), trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.startSources()
            host.updateNow()
            pictures.append(try ["ink", "words", "wave"].map { NSBitmapImageRep(cgImage: try XCTUnwrap(host.artworkImage(source: $0, scale: 2), "\($0) \(original)")) })
            XCTAssertNil(host.artworkImage(source: "none", scale: 2))
        }
        for (old, new) in zip(pictures[0], pictures[1]) {
            XCTAssertEqual([old.pixelsWide, old.pixelsHigh], [new.pixelsWide, new.pixelsHigh])
            XCTAssertEqual(new.colorAt(x: 0, y: 0)?.alphaComponent, 0)
            let colors = (0 ..< new.pixelsHigh).flatMap { y in (0 ..< new.pixelsWide).compactMap { new.colorAt(x: $0, y: y) } }.filter { $0.alphaComponent > 0.4 }
            XCTAssertGreaterThan(colors.filter { $0.greenComponent < 0.3 }.count, 20)
            XCTAssertFalse(colors.contains { $0.redComponent > 0.5 })
        }
        for picture in pictures {
            let ink = picture.dropFirst().map { image in
                (0 ..< image.pixelsHigh).reduce(CGFloat(0)) { sum, y in (0 ..< image.pixelsWide).reduce(sum) { $0 + (image.colorAt(x: $1, y: y)?.alphaComponent ?? 0) } }
            }
            XCTAssertEqual(ink[0], ink[1], accuracy: ink[0] * 0.05)
        }
    }

    func testAPressThatAsksTheWindowEndsWhenAnotherViewCoversThePage() throws {
        let document = try LoomCompiler.compile("""
            state taps = 0
            state holds = 0
            Rect().fill(.accent).frame(width: 80, height: 40).onTap { taps += 1 }.onLongPress { holds += 1 }.windowPointerPress()
            """)
        let app = LoomApplicationPage(id: "window", document: document, context: context(.light, nil), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 80, height: 40), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), root = NSView(frame: host.frame), window = self.window(host.frame, root)
        defer { app.page?.close(); window.close() }
        app.onFailure = { XCTFail(String(describing: $0)) }
        root.addSubview(host)
        app.startSources()
        host.updateNow()
        func mouse(_ type: NSEvent.EventType, _ flags: NSEvent.ModifierFlags = []) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: CGPoint(x: 40, y: 20), modifierFlags: flags, timestamp: 1,
                                             windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        }
        host.mouseDown(with: try mouse(.leftMouseDown))
        host.mouseUp(with: try mouse(.leftMouseUp))
        XCTAssertEqual(app.value(of: "taps"), .int(1))
        host.mouseDown(with: try mouse(.leftMouseDown))
        let cover = NSView(frame: root.bounds)
        root.addSubview(cover)
        host.mouseUp(with: try mouse(.leftMouseUp))
        XCTAssertEqual(app.value(of: "taps"), .int(1))
        cover.removeFromSuperview()
        RunLoop.main.run(until: Date() + 0.5)
        host.mouseDown(with: try mouse(.leftMouseDown))
        host.mouseUp(with: try mouse(.leftMouseUp, .control))
        RunLoop.main.run(until: Date() + 0.5)
        XCTAssertEqual([app.value(of: "taps"), app.value(of: "holds")], [.int(1), .int(0)])
        host.mouseDown(with: try mouse(.leftMouseDown))
        host.mouseUp(with: try mouse(.leftMouseUp))
        XCTAssertEqual(app.value(of: "taps"), .int(2))
    }

    func testADoubleClickReachesADirectPageThatAlsoDrags() throws {
        let document = try LoomCompiler.compile("""
            state doubles = 0
            Rect().fill(.accent).frame(width: 80, height: 40).onDoubleTap { doubles += 1 }.onDrag {}
            """)
        let app = LoomApplicationPage(id: "double", document: document, context: context(.light, nil), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 80, height: 40), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.onFailure = { XCTFail(String(describing: $0)) }
        app.startSources()
        host.updateNow()
        for (clicks, doubles) in [(1, 0), (2, 1), (1, 1)] {
            for (type, press) in [(NSEvent.EventType.leftMouseDown, host.mouseDown), (.leftMouseUp, host.mouseUp)] {
                press(try XCTUnwrap(NSEvent.mouseEvent(with: type, location: CGPoint(x: 40, y: 20), modifierFlags: [], timestamp: 1,
                                                       windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: clicks, pressure: 1)))
            }
            XCTAssertEqual(app.value(of: "doubles"), .int(doubles))
        }
    }

    func testBothPagesOpenTheSameTextMenuAndCopyTheSameText() throws {
        let document = try LoomCompiler.compile("""
            state link = ""
            VStack(alignment: .leading, spacing: 0) {
                Text(spans: [["text": "Read "], ["text": "the guide", "link": "guide"], ["text": " now", "weight": "bold"]]).onLink { link = url }.selectable().id("spans")
                Text("Open **this** [page](page)").markdown().selectable().id("mark")
                Text("Plain words").onLink { link = url }.id("plain")
                Text("Nothing here").id("none")
            }.fillWidth().fillHeight()
            """)
        var told: [[String]] = []
        for original in [true, false] {
            var seen: [String] = [], context = context(.light, original ? nil : "menus")
            context.textMenu = { view, menu in
                seen.append("\(menu.text)|\(menu.link ?? "-")|\(menu.linkValue.map { "\($0)" } ?? "-")|\(menu.linkText ?? "-")|\(menu.selectionRange.map { "\($0)" } ?? "-")|\(menu.attributedText?.string ?? "-")|\(view.selectedPageText?.text ?? "-")")
            }
            context.copyAttributedText = { text in
                var links: [String] = []
                text.enumerateAttribute(.link, in: NSRange(location: 0, length: text.length)) { value, _, _ in if let value { links.append("\(value)") } }
                seen.append("copy \(text.string) \(links)")
                return true
            }
            let app = LoomApplicationPage(id: "menus", document: document, context: context, initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 300, height: 80), trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.startSources()
            host.updateNow()
            func mouse(_ type: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat, clicks: Int = 1) throws -> NSEvent {
                try XCTUnwrap(NSEvent.mouseEvent(with: type, location: host.convert(CGPoint(x: x, y: y), to: nil), modifierFlags: [], timestamp: 1,
                                                 windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: clicks, pressure: 1))
            }
            for (id, x) in [("spans", 10), ("spans", 60), ("mark", 10), ("mark", 75), ("plain", 20), ("none", 20)] as [(String, CGFloat)] {
                host.mouseDown(with: try mouse(.leftMouseDown, 250, 75))
                host.mouseUp(with: try mouse(.leftMouseUp, 250, 75))
                host.updateNow()
                seen.append("\(id) \(x)")
                let row = try XCTUnwrap(host.pageRect(id: id, skipHidden: true))
                host.rightMouseDown(with: try mouse(.rightMouseDown, row.minX + x, row.midY))
                host.updateNow()
            }
            let row = try XCTUnwrap(host.pageRect(id: "spans", skipHidden: true))
            host.mouseDown(with: try mouse(.leftMouseDown, 250, 75))
            host.mouseUp(with: try mouse(.leftMouseUp, 250, 75))
            for _ in 0 ..< 3 { host.updateNow() }
            let plain = try pixels(app)
            host.mouseDown(with: try mouse(.leftMouseDown, 60, row.midY, clicks: 2))
            host.mouseUp(with: try mouse(.leftMouseUp, 60, row.midY, clicks: 2))
            XCTAssertNotEqual(try pixels(app), plain, "\(original)")
            XCTAssertTrue(host.tryToPerform(#selector(NSText.copy(_:)), with: nil))
            told.append(seen)
        }
        XCTAssertEqual(told[0], told[1], "\n\(told[0])\n\(told[1])")
        XCTAssertTrue(told[1].contains { $0.hasPrefix("the guide|guide|guide|the guide") }, "\(told[1])")
        XCTAssertEqual(told[1].last, "copy the guide [\"guide\"]")
    }

    func testAPageTellsItsChangesOutsideAWindow() throws {
        let document = try LoomCompiler.compile("""
            state shown = 0
            Rect().fill(.accent).frame(width: 80, height: 40 + shown)
            """)
        for original in [true, false] {
            for frame in [CGRect(x: 0, y: 0, width: 80, height: 40), .zero] {
                let app = LoomApplicationPage(id: "observed", document: document, context: context(.light, original ? nil : "observed"), initialState: [:], frame: frame, trust: .app)
                defer { app.page?.close() }
                XCTAssertTrue(app.platformView is LoomMacPageView)
                var seen: [LoomApp.Value?] = []
                app.startSources()
                app.platformView.updateNow()
                app.platformView.onUpdate = { [weak app] _ in seen.append(app?.value(of: "shown")) }
                for value in 1 ... 2 {
                    app.set(["shown": .int(value)])
                    drain()
                }
                XCTAssertEqual(seen, [.int(1), .int(2)], "\(original) \(frame)")
            }
        }
    }

    func testDirectPageHearsAPressThatIsHeld() throws {
        let schedule = LoomMacPageView.scheduleLongPressWork
        var held: DispatchWorkItem?, delay = 0.0
        LoomMacPageView.scheduleLongPressWork = { (delay, held) = ($0, $1) }
        defer { LoomMacPageView.scheduleLongPressWork = schedule }
        let document = try LoomCompiler.compile("""
            state taps = 0
            state holds = 0
            Rect().fill(.accent).frame(width: 80, height: 40).onTap { taps += 1 }.onLongPress { holds += 1 }.longPressDelay(0)
            """)
        let app = LoomApplicationPage(id: "hold", document: document, context: context(.light, "hold"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 80, height: 40), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.layoutSubtreeIfNeeded()
        func mouse(_ type: NSEvent.EventType) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: CGPoint(x: 40, y: 20), modifierFlags: [], timestamp: 1,
                                             windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        }
        host.mouseDown(with: try mouse(.leftMouseDown))
        XCTAssertEqual(delay, 0)
        try XCTUnwrap(held).perform()
        XCTAssertEqual(app.value(of: "holds"), .int(1))
        host.mouseUp(with: try mouse(.leftMouseUp))
        XCTAssertEqual(app.value(of: "taps"), .int(0))
        held = nil
        host.mouseDown(with: try mouse(.leftMouseDown))
        host.mouseUp(with: try mouse(.leftMouseUp))
        XCTAssertEqual(held?.isCancelled, true)
        XCTAssertEqual(app.value(of: "taps"), .int(1))
    }

    func testDirectPageRoutesKeysPastesAndShakesLikeTheOriginalPage() throws {
        let host = LoomLibrary(name: "host", summary: "", functions: [LoomFunction("pass", [], kind: .action, summary: "")])
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries([host]))
        libraries.implementAction("host.pass") { _, call in (call.origin as? any LoomPageView)?.passEvent() }
        let document = try LoomCompiler.compile("""
            import host
            state last = ""
            state query = ""
            state taps = 0
            on key(name) { if name == "left" { host.pass() } else { last = name } }
            on fieldKey(name, id) { if name == "down" { last = id + name } else { host.pass() } }
            on paste(id, text) { if text == "keep" { host.pass() } else { last = id + text } }
            VStack(spacing: 0) {
                Rect().fill(.accent).frame(width: 200, height: 40).id("box").onTap { taps += 1 }
                TextField("Search", text: $query).id("search").frame(width: 200, height: 40)
            }
            """, libraries: libraries)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        context.platform.directPage = "keys"
        context.nativeControls = [.textField]
        context.makeNativeControl = { _, _ in nil }
        let app = LoomApplicationPage(id: "keys", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app)
        let view = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = self.window(view.frame, view)
        defer { app.page?.close(); window.close() }
        app.startSources()
        view.layoutSubtreeIfNeeded()
        window.makeFirstResponder(view)

        func shaken() -> Int {
            var layers = view.layer.map { [$0] } ?? [], count = 0
            while let layer = layers.popLast() {
                if layer.animation(forKey: "position") != nil { count += 1; layer.removeAllAnimations() }
                layers += layer.sublayers ?? []
            }
            return count
        }
        XCTAssertNotNil(view.attachmentLayer(id: "box"))
        XCTAssertTrue(view.handleTaking("key", [.string("up")]))
        XCTAssertFalse(view.handleTaking("key", [.string("left")]))
        XCTAssertFalse(view.handleTaking("missing"))
        XCTAssertEqual(app.value(of: "last"), .string("up"))
        XCTAssertFalse(view.reservesNavigationKey("tab"))
        XCTAssertFalse(view.fieldKey("down", send: true))
        view.send([.int(5), .bool(true)])
        XCTAssertTrue(view.reservesNavigationKey("tab"))
        XCTAssertTrue(view.reservesNavigationKey("space"))
        XCTAssertFalse(view.reservesNavigationKey("up"))

        let beep = LoomModalMorph.beep
        var beeps = 0
        LoomModalMorph.beep = { beeps += 1 }
        defer { LoomModalMorph.beep = beep }
        view.shake(id: "missing", silent: true)
        view.shake(id: "box", silent: true)
        XCTAssertEqual(beeps, 0)
        XCTAssertGreaterThan(shaken(), 0)
        view.shakeWhole(id: "box")
        XCTAssertGreaterThan(shaken(), 0)
        XCTAssertEqual(beeps, 1)
        XCTAssertNil(view.focusedFieldId)
        XCTAssertNil(view.textInputResponder(id: "missing"))
        XCTAssertTrue(view.textInputResponder(id: "search") === view)
        view.shake(id: "search", silent: false)
        XCTAssertEqual(beeps, 2)
        XCTAssertEqual(view.focusedFieldId, "search")

        for name in ["tab", "space", "left"] { XCTAssertFalse(view.reservesNavigationKey(name)) }
        XCTAssertFalse(view.keyFieldTakes(123))
        XCTAssertTrue(view.fieldKey("down", send: true))
        XCTAssertFalse(view.fieldKey("up", send: true))
        XCTAssertEqual(app.value(of: "last"), .string("searchdown"))
        XCTAssertFalse(view.paste("keep"))
        XCTAssertTrue(view.paste("taken"))
        XCTAssertEqual(app.value(of: "last"), .string("searchtaken"))
        XCTAssertEqual(app.value(of: "query"), .string(""))
        XCTAssertFalse(view.hasEnteredText)
        func place(_ length: Int) -> CGRect {
            view.convert(window.convertFromScreen(view.firstRect(forCharacterRange: NSRange(location: 0, length: length), actualRange: nil)), from: nil)
        }
        let caret = place(0)
        XCTAssertEqual(caret.minX, 0, accuracy: 0.5)
        XCTAssertLessThan(caret.height, 24)
        XCTAssertEqual(caret.midY, 60, accuracy: 2)
        view.insertText("keep", replacementRange: NSRange(location: NSNotFound, length: 0))
        view.updateNow()
        XCTAssertEqual(place(1).minX, 0, accuracy: 0.5)
        XCTAssertEqual(place(1).height, caret.height)
        XCTAssertEqual(app.value(of: "query"), .string("keep"))
        XCTAssertTrue(view.hasEnteredText)
    }

    func testHostFollowsTheFirstScrollOfBothPages() throws {
        let document = try LoomCompiler.compile("""
            state rows = range(40)
            state offset = 0
            VStack(spacing: 0) {
                Text("Title " + str(offset)).frame(height: 20)
                ScrollView { List(spacing: 0) { for row in rows key row { Rect().fill(.accent).frame(width: 100, height: 20) }.rowHeight(20) } }.id("list").fillWidth().fillHeight()
            }
            """)
        var told: [[CGFloat]] = [], places: [CGFloat] = []
        for original in [true, false] {
            let app = LoomApplicationPage(id: "scroll", document: document, context: context(.light, original ? nil : "scroll"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 200, height: 220), trust: .app)
            let host = try XCTUnwrap(app.platformView)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            host.setScrollInsets(top: 30, bottom: 10)
            app.startSources()
            host.updateNow()
            var seen: [CGFloat] = []
            func note(_ scroll: any LoomScrollMetrics) {
                seen += [scroll.scrollOffset.y, scroll.contentSize.height, scroll.frame.height, scroll.contentInsetTop, scroll.contentInsetBottom]
            }
            note(try XCTUnwrap(host.pageScroll))
            host.followPageScroll { note($0); app.set(["offset": .double($0.scrollOffset.y)]) }
            for y in [120.0, 120, 400, 0] {
                host.scrollPage(to: y, animated: false)
                host.updateNow()
                XCTAssertFalse(!original && host.hasPendingUpdate)
            }
            told.append(seen)
            let wheel = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -30, wheel2: 0, wheel3: 0))
            wheel.location = CGPoint(x: -500, y: -500)
            let event = try XCTUnwrap(NSEvent(cgEvent: wheel))
            host.scrollWheel(with: event)
            host.updateNow()
            XCTAssertEqual(host.pageScroll?.scrollOffset.y, 30, "\(original)")
            host.holdRows(in: "list", at: .init(key: .int(10), offset: 5))
            XCTAssertEqual(host.rowPosition(in: "list")?.key, .int(10))
            for (first, held) in [(-5, true), (-8, false)] {
                if !held { host.holdRows(in: "list", at: nil) }
                app.set(["rows": .list((first ..< 40).map { .int($0) })])
                host.updateNow()
                places.append(try XCTUnwrap(host.pageScroll).scrollOffset.y)
            }
        }
        XCTAssertEqual(places, [325, 385, 325, 385])
        XCTAssertEqual(told[0], [0, 840, 200, 30, 10, 120, 840, 200, 30, 10, 400, 840, 200, 30, 10, 0, 840, 200, 30, 10])
        XCTAssertEqual(told[1], told[0])
    }

    func testBothPagesPassTheSameClicksToTheHost() throws {
        final class Box: LoomNativeControl {
            let view = NSView(), hitPolicy: LoomNativeHitPolicy
            init(_ policy: LoomNativeHitPolicy) { hitPolicy = policy }
            func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
        }
        let document = try LoomCompiler.compile("""
            state late = false
            ZStack(alignment: .topLeading) {
                Rect().fill(.accent).frame(width: 40, height: 40)
                Rect().fill(.clear).frame(width: 40, height: 40).margin(leading: 50).onTap { late = true }
                Media("native").frame(width: 40, height: 40).margin(leading: 100)
                Media("passing").frame(width: 40, height: 40).margin(leading: 150)
            }.frame(width: 200, height: 120, alignment: .topLeading)
            """)
        let points = [20.0, 70, 120, 170, 195].flatMap { x in [20.0, 90].map { CGPoint(x: x, y: $0) } }
        var answers: [[String]] = []
        for choice in ["default", "clicks"] {
            let app = LoomApplicationPage(id: "clicks", document: document, context: context(.light, choice), initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 120),
                                          media: { element, _ in Box(element.style.image == "passing" ? .none : .view) }, trust: .app)
            let host = try XCTUnwrap(app.platformView)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let below = NSView(frame: host.frame), root = NSView(frame: host.frame)
            root.addSubview(below)
            root.addSubview(host)
            let window = self.window(host.frame, root)
            defer { app.page?.close(); window.close() }
            var layouts = 0
            host.onHostLayout = { layouts += 1 }
            app.startSources()
            host.updateNow()
            host.needsLayout = true
            host.layoutSubtreeIfNeeded()
            XCTAssertGreaterThan(layouts, 0)
            XCTAssertEqual(host.measurePage(in: CGSize(width: 200, height: CGFloat.infinity)), CGSize(width: 200, height: 120))
            func hits() -> [String] {
                points.map { point in
                    let hit = root.hitTest(root.convert(host.convert(point, to: nil), from: nil))
                    return hit === host ? "page" : hit === below ? "below" : hit === root || hit == nil ? "none" : "native"
                }
            }
            var answer = hits()
            host.backgroundToken = "clear"
            host.passesThroughUnpainted = true
            answer += hits()
            host.claimsUnhandledHit = { $0.x > 190 }
            answer += hits()
            (host.claimsUnhandledHit, host.passesThroughUnpainted, host.passesThroughNonInteractive) = (nil, false, true)
            answer += hits()
            host.passesThroughNonInteractive = false
            host.hitTestRegions = [CGRect(x: 0, y: 0, width: 60, height: 60)]
            answer += hits()
            answers.append(answer)
        }
        XCTAssertEqual(answers[0], answers[1])
        XCTAssertEqual(Set(answers[0]), ["page", "below", "native"])
    }

    func testContentAboveNativesStaysAboveTheMediaOfBothPages() throws {
        final class Box: LoomNativeControl {
            let view = NSView()
            init() { view.wantsLayer = true; view.layer?.backgroundColor = CGColor(srgbRed: 0, green: 1, blue: 0, alpha: 1) }
            func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
        }
        let document = try LoomCompiler.compile("""
            state taps = 0
            ZStack(alignment: .topLeading) {
                Media("native").frame(width: 80, height: 40)
                Rect().fill("#ff0000").frame(width: 40, height: 40).onTap { taps += 1 }.aboveNatives()
            }.frame(width: 80, height: 40, alignment: .topLeading)
            """)
        for choice in ["default", "above"] {
            let app = LoomApplicationPage(id: "above", document: document, context: context(.light, choice), initialState: [:], frame: CGRect(x: 0, y: 0, width: 80, height: 40),
                                          media: { _, _ in Box() }, trust: .app)
            let host = try XCTUnwrap(app.platformView)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let root = NSView(frame: host.frame)
            root.addSubview(host)
            let window = self.window(host.frame, root)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            window.displayIfNeeded()
            let surface = try XCTUnwrap(host.layer)
            let image = NSBitmapImageRep(cgImage: try XCTUnwrap(LoomLayerSnapshot.image(of: surface.sublayers ?? [], in: surface.bounds, relativeTo: surface, scale: 1)))
            for (x, red) in [(image.pixelsWide / 4, true), (image.pixelsWide * 3 / 4, false)] {
                let color = try XCTUnwrap(image.colorAt(x: x, y: image.pixelsHigh / 2))
                XCTAssertEqual([color.redComponent > 0.8, color.greenComponent > 0.8], [red, !red], "\(choice) \(x)")
            }
            XCTAssertTrue(root.hitTest(CGPoint(x: 20, y: 20)).map { $0.isDescendant(of: host) && !($0.superview === host && $0.layer?.backgroundColor?.components?[1] == 1) } == true, choice)
            XCTAssertTrue(root.hitTest(CGPoint(x: 60, y: 20))?.superview === host, choice)
        }
    }

    func testHostedViewsKeepTheOrderOfTheDocumentOnBothPages() throws {
        final class Box: LoomNativeControl {
            let view = NSView(), hitPolicy: LoomNativeHitPolicy
            var updates = 0
            init(_ element: Element) {
                hitPolicy = element.style.image == "pass" ? .none : .view
                view.wantsLayer = true
                let level = CGFloat(element.style.image.utf8.reduce(0) { $0 &+ Int($1) } % 7) / 7
                view.layer?.backgroundColor = CGColor(srgbRed: level, green: 1 - level, blue: 0.4, alpha: 1)
            }
            func update(_ element: Element, theme: LoomTheme, animated: Bool) { updates += 1 }
        }
        final class Art: LoomHostedLayer {
            let layer = CALayer()
            func update(_ element: Element, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) { layer.backgroundColor = theme.color(nil, default: "accent") }
        }
        let document = try LoomCompiler.compile("""
            meta nativesFollowPaintOrder = true
            meta aboveNativesInScrolls = true
            state order = ["one", "two"]
            state fade = 1.0
            ZStack(alignment: .topLeading) {
                Rect().fill(.secondary).frame(width: 240, height: 220)
                Rect().fill("#3060ff").frame(width: 60, height: 60).margin(leading: 5, top: 5).belowNatives()
                Media("under").frame(width: 90, height: 50).margin(leading: 10, top: 10)
                Media("pass").frame(width: 90, height: 50).margin(leading: 40, top: 20)
                Rect().fill("#00c0ff").frame(width: 24, height: 12).margin(leading: 80, top: 40)
                Media("layer:art").frame(width: 22, height: 22).margin(leading: 135, top: 4)
                Rect().fill("#ff2010").frame(width: 30, height: 30).margin(leading: 15, top: 15).onTap { fade = 1.0 }.aboveNatives()
                Media("raised").frame(width: 20, height: 40).margin(leading: 30, top: 25).aboveNatives()
                ZStack(alignment: .topLeading) { Media("clipped").frame(width: 80, height: 40) }.frame(width: 40, height: 40).margin(leading: 140, top: 30).cornerRadius(12).clip()
                ZStack(alignment: .topLeading) {
                    for name in order key name { Media(name).frame(width: 30, height: 30).margin(leading: name == "one" ? 190 : 205, top: name == "one" ? 10 : 20) }
                }.opacity(fade)
                ScrollView {
                    ZStack(alignment: .topLeading) {
                        Rect().fill("#806020").frame(width: 220, height: 300)
                        Media("scrolled").frame(width: 120, height: 70).margin(leading: 20, top: 40)
                        Rect().fill("#20c040").frame(width: 24, height: 20).margin(leading: 100, top: 50)
                        Rect().fill(.accent).cornerRadius(4).frame(width: 40, height: 24).margin(leading: 40, top: 60).onTap { fade = 1.0 }.aboveNatives()
                        Rect().fill("#ff2010").frame(width: 20, height: 20).margin(leading: 190, top: 170).id("low")
                    }.frame(width: 220, height: 300)
                }.frame(width: 220, height: 100).margin(leading: 10, top: 100)
            }.frame(width: 240, height: 220, alignment: .topLeading)
            """)
        let frame = CGRect(x: 0, y: 0, width: 240, height: 220)
        var first: [[Data]] = []
        for (theme, lifts) in [(LoomTheme.light, false), (.dark, false), (.light, true), (.dark, true)] {
            var pictures: [[Data]] = [], hits: [[String]] = []
            for choice in ["default", "order"] {
                var boxes: [String: Box] = [:]
                let app = LoomApplicationPage(id: "order", document: document, context: context(theme, choice), initialState: [:], frame: frame,
                                              media: { element, _ in let box = Box(element); boxes[element.style.image] = box; return box },
                                              layers: { $0.style.image == "layer:art" ? Art() : nil }, trust: .app)
                let host = try XCTUnwrap(app.platformView), root = NSView(frame: frame)
                XCTAssertTrue(app.platformView is LoomMacPageView)
                host.liftsContentOverMedia = lifts
                root.addSubview(host)
                let window = self.window(frame, root)
                defer { app.page?.close(); window.close() }
                app.startSources()
                var seen: [Data] = [], names: [String] = []
                func look() throws {
                    host.updateNow()
                    window.displayIfNeeded()
                    let layer = try XCTUnwrap(host.layer)
                    for scale in [1.0, 2] {
                        layer.sublayers?.forEach { $0.contentsScale = scale }
                        let image = try XCTUnwrap(LoomLayerSnapshot.image(of: layer.sublayers ?? [], in: layer.bounds, relativeTo: layer, scale: scale))
                        seen.append(try XCTUnwrap(image.dataProvider?.data as Data?))
                    }
                    for y in stride(from: 5.0, to: 220, by: 10) {
                        for x in stride(from: 5.0, to: 240, by: 10) {
                            let hit = root.hitTest(host.convert(CGPoint(x: x, y: y), to: root))
                            names.append(boxes.first { entry in hit?.isDescendant(of: entry.value.view) == true }?.key ?? (hit == nil ? "" : "page"))
                        }
                    }
                }
                try look()
                app.set(["order": .list([.string("two"), .string("one")]), "fade": .double(0.4)])
                try look()
                XCTAssertTrue(host.reveal(id: "low", animated: false, flash: false))
                try look()
                let updates = boxes.mapValues(\.updates)
                app.set(["fade": .double(0.4)])
                host.needsLayout = true
                host.updateNow()
                XCTAssertEqual(boxes.mapValues(\.updates), updates)
                XCTAssertEqual(Set(boxes.keys), ["under", "pass", "raised", "clipped", "one", "two", "scrolled"])
                pictures.append(seen)
                hits.append(names)
            }
            for (index, (old, new)) in zip(pictures[0], pictures[1]).enumerated() {
                XCTAssertEqual(old.count, new.count)
                XCTAssertEqual(zip(old, new).filter { abs(Int($0) - Int($1)) > 1 }.count, 0, "\(theme.isDark) \(lifts) \(index)")
            }
            XCTAssertEqual(Set(pictures[1]).count, pictures[1].count)
            first.append(pictures[1])
            XCTAssertEqual(hits[0], hits[1])
            XCTAssertEqual(Set(hits[1]), ["page", "under", "raised", "clipped", "one", "two", "scrolled"])
        }
        XCTAssertNotEqual(first[0], first[1])
        XCTAssertNotEqual(first[2], first[3])
        XCTAssertNotEqual(first[0], first[2])
    }

    func testAFlightLandsOnARowThatJoinsTheEndOfAListOnBothPages() throws {
        runFrames()
        let document = try LoomCompiler.compile("""
            state rows = [1, 2, 3, 4, 5, 6, 7, 8]
            state got = 0
            state fly = 0
            ScrollView(anchor: .bottom) {
                LazyVStack(spacing: 0) {
                    for k in rows key k {
                        VStack { Rect().fill("#208040").frame(width: 200, height: 40) }.fillWidth().frame(height: 40)
                            .onFlight { got = k }
                            .flightTarget(fly == k ? "send" : "", hold: 0.25)
                            .transition(.insertion(.move(edge: .bottom)))
                    }
                }.fillWidth()
            }.fillWidth().fillHeight().id("list")
            """)
        LoomFlights.reduceMotion = { false }
        defer { LoomFlights.reduceMotion = LoomFlights.defaultReduceMotion }
        for choice in ["default", "flight"] {
            let app = LoomApplicationPage(id: "flight", document: document, context: context(.light, choice), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 300, height: 160), images: nil, trust: .app)
            let host = try XCTUnwrap(app.platformView as? any LoomPageView), window = self.window(host.frame, host)
            defer { LoomFlights.cancel("send", in: window, animated: false); app.page?.close(); window.close() }
            (host.rigidListRows, host.structuralAnimation) = (true, 0.3)
            host.setScrollInsets(top: 20, bottom: 30)
            app.startSources()
            host.updateNow()
            XCTAssertTrue(LoomFlights.launch(LoomFlightLaunch(id: "send", frame: CGRect(x: 10, y: 5, width: 80, height: 20), timeout: 5), in: window))
            host.set("fly", LoomApp.Value.int(9))
            host.holdRows(in: "list", at: LoomScrollPosition(key: .int(8), offset: 90))
            host.set("rows", LoomApp.Value.list((1 ... 9).map { .int($0) }))
            host.updateNow()
            XCTAssertEqual(host.value(of: "got"), LoomApp.Value.int(0), choice)
            host.jumpRows(in: "list", to: 1000, duration: 0.3)
            host.updateNow()
            XCTAssertEqual(host.value(of: "got"), LoomApp.Value.int(9), choice)
        }
    }

    func testAFlightLandsTheSameWayOnBothPages() throws {
        let document = try LoomCompiler.compile("""
            state rows = [1]
            state got = []
            state ghost = ""
            VStack(alignment: .leading, spacing: 10) {
                for k in rows key k {
                    ZStack(alignment: .topLeading) {
                        Rect().fill("#208040").frame(width: 120 + k * 10, height: 40)
                        Image("cover").frame(width: 24, height: 24).margin(leading: 4, top: 8)
                        Text("row \\(k)").margin(leading: 40, top: 10)
                        if k == 2 && ghost != "" { Image(ghost).frame(width: 20, height: 20).margin(leading: 100, top: 10) }
                    }.frame(width: 120 + k * 10, height: 40, alignment: .topLeading).margin(leading: 60)
                        .flightTarget("send", hold: 0.25, standIn: true)
                        .onFlight { got = got + [mergeRecord(landing, ["k": k, "ghost": "", "since": 0])]; ghost = landing.ghost }
                        .id("row\\(k)")
                }
            }.frame(width: 300, height: 160, alignment: .topLeading)
            """)
        let covers = FakeImageSource()
        (covers.prefix, covers.synchronous) = ("cover", false)
        let drawing = try XCTUnwrap(CGContext(data: nil, width: 20, height: 20, bitsPerComponent: 8, bytesPerRow: 0, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        drawing.setFillColor(CGColor(srgbRed: 0.9, green: 0.2, blue: 0.1, alpha: 1))
        drawing.fill(CGRect(x: 0, y: 0, width: 20, height: 10))
        drawing.setFillColor(CGColor(srgbRed: 0.1, green: 0.3, blue: 0.9, alpha: 1))
        drawing.fill(CGRect(x: 0, y: 10, width: 20, height: 10))
        let picture = try XCTUnwrap(drawing.makeImage())
        LoomFlights.reduceMotion = { false }
        defer { LoomFlights.reduceMotion = LoomFlights.defaultReduceMotion }
        for theme in [LoomTheme.light, .dark] {
            var pictures: [[Data]] = [], records: [LoomApp.Value?] = []
            for choice in ["default", "flight"] {
                let app = LoomApplicationPage(id: "flight", document: document, context: context(theme, choice), initialState: [:],
                                              frame: CGRect(x: 20, y: 30, width: 300, height: 160), images: covers, trust: .app)
                let host = try XCTUnwrap(app.platformView), root = NSView(frame: CGRect(x: 0, y: 0, width: 340, height: 220))
                XCTAssertTrue(app.platformView is LoomMacPageView)
                root.wantsLayer = true
                root.addSubview(host)
                let window = self.window(root.frame, root)
                defer { LoomFlights.cancel("send", in: window, animated: false); app.page?.close(); window.close() }
                app.startSources()
                var seen: [Data] = []
                func look() throws {
                    host.updateNow()
                    window.displayIfNeeded()
                    for scale in [1.0, 2] {
                        let image = try XCTUnwrap(LoomLayerSnapshot.image(of: try XCTUnwrap(root.layer), native: (CGFloat(scale), LoomRasterSpace.sRGB)))
                        seen.append(try XCTUnwrap(image.dataProvider?.data as Data?))
                    }
                }
                try look()
                XCTAssertTrue(LoomFlights.launch(LoomFlightLaunch(id: "send", frame: CGRect(x: 10, y: 5, width: 80, height: 20), cornerRadius: 6, snapshot: picture,
                                                                  anchors: ["text": CGPoint(x: 30, y: 12)], timeout: 5), in: window))
                host.needsLayout = true
                host.updateNow()
                XCTAssertEqual(app.value(of: "got"), .list([]), "a target present at launch is not a new arrival")
                app.set(["rows": .list([.int(1), .int(2)])])
                try look()
                XCTAssertFalse(LoomFlights.isPending("send", in: window))
                let landing = try XCTUnwrap(LoomFlights.landings.first { $0.record.window === window })
                XCTAssertFalse(landing.host.layer?.sublayers?.isEmpty ?? true)
                XCTAssertNil(host.snapshot(id: "row2", scale: 1))
                XCTAssertNotNil(host.snapshot(id: "row1", scale: 1))
                records.append(app.value(of: "got"))
                let landed = expectation(description: "landed")
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { landed.fulfill() }
                wait(for: [landed], timeout: 5)
                XCTAssertFalse(LoomFlights.isActive("send", in: window))
                XCTAssertNil(landing.host.superview)
                XCTAssertNotNil(host.snapshot(id: "row2", scale: 1))
                try look()
                pictures.append(seen)
            }
            guard case let .list(got)? = records[1] else { return XCTFail("no landing") }
            XCTAssertEqual(got.count, 1)
            XCTAssertEqual(records[0], records[1])
            for (index, (old, new)) in zip(pictures[0], pictures[1]).enumerated() {
                XCTAssertEqual(old.count, new.count)
                XCTAssertEqual(zip(old, new).filter { abs(Int($0) - Int($1)) > 1 }.count, 0, "\(theme.isDark) \(index)")
            }
            XCTAssertNotEqual(pictures[1][0], pictures[1][2])
        }
    }

    func testAPageThatGrowsWhileItIsShownDrawsItsNewPart() throws {
        let document = try LoomCompiler.compile("""
            state rows = 2
            on grow { rows = 6 }
            VStack(spacing: 0) { for k in range(rows) key k { Rect().fill("#2080c0").frame(width: 80, height: 20).id("row\\(k)") } }.id("all")
            """)
        for place in ["update", "layout"] {
            let app = LoomApplicationPage(id: "grow", document: document, context: context(.light, "grow"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 80, height: 40), trust: .app)
            let host = try XCTUnwrap(app.platformView)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let window = self.window(CGRect(x: 0, y: 0, width: 80, height: 120), host)
            defer { app.page?.close(); window.close() }
            host.frame.size = CGSize(width: 80, height: 40)
            app.startSources()
            host.updateNow()
            var grown = false
            let resize = { [weak host] in if grown { host?.frame.size = CGSize(width: 80, height: 120) } }
            if place == "update" { host.onUpdate = { _ in resize() } } else { host.onHostLayout = resize }
            grown = true
            _ = host.handleTaking("grow", [], directInput: false)
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.3))
            window.displayIfNeeded()
            let layer = try XCTUnwrap(host.layer)
            XCTAssertEqual(layer.bounds.height, 120)
            let image = try XCTUnwrap(LoomLayerSnapshot.image(of: layer.sublayers ?? [], in: layer.bounds, relativeTo: layer, scale: 1))
            let pixels = [UInt8](try XCTUnwrap(image.dataProvider?.data as Data?))
            for y in [10, 50, 110] { XCTAssertNotEqual(pixels[y * image.bytesPerRow + 40 * 4 + 3], 0, "\(place) \(y)") }
        }
    }

    func testAValueSetWhileTheHostLaysOutIsPlacedAtOnce() throws {
        let document = try LoomCompiler.compile("""
            state strip = false
            VStack(spacing: 0) {
                ZStack {}.fillWidth().grow(1).id("content")
                if strip { ZStack {}.fillWidth().frame(height: 30).id("strip") }
            }.fillWidth().fillHeight()
            """)
        for choice in ["default", "strip"] {
            let app = LoomApplicationPage(id: "strip", document: document, context: context(.light, choice), initialState: [:], frame: CGRect(x: 0, y: 0, width: 80, height: 120), trust: .app)
            let host = try XCTUnwrap(app.platformView)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            defer { app.page?.close() }
            app.startSources()
            host.updateNow()
            var seen: [CGRect?] = []
            host.onHostLayout = { [weak host] in
                host?.set("strip", .bool(true))
                host?.updateNow()
                seen = [host?.pageRect(id: "content"), host?.pageRect(id: "strip")]
            }
            host.needsLayout = true
            host.layoutSubtreeIfNeeded()
            XCTAssertEqual(seen, [CGRect(x: 0, y: 0, width: 80, height: 90), CGRect(x: 0, y: 90, width: 80, height: 30)], choice)
        }
    }

    func testAReleasedNativeIsNotMadeAgain() throws {
        final class Box: LoomNativeControl {
            let view = NSView()
            func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
        }
        let document = try LoomCompiler.compile("""
            state width = 80
            on grow { width = 60 }
            Media("native").id("native").frame(width: width, height: 40)
            """)
        for choice in ["default", "released"] {
            var made = 0
            let app = LoomApplicationPage(id: "released", document: document, context: context(.light, choice), initialState: [:], frame: CGRect(x: 0, y: 0, width: 80, height: 40),
                                          media: { _, _ in made += 1; return Box() }, trust: .app)
            let host = try XCTUnwrap(app.platformView)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            let view = try XCTUnwrap(host.releaseNative(id: "native"))
            view.removeFromSuperview()
            _ = host.handleTaking("grow", [], directInput: false)
            host.updateNow()
            XCTAssertEqual(made, 1, choice)
            XCTAssertNil(host.releaseNative(id: "native"), choice)
        }
    }

    private func onBothPages(_ source: String, _ size: CGSize = CGSize(width: 200, height: 200), media: LoomNativeControlFactory? = nil,
                             _ body: (LoomApplicationPage, any LoomPageView, String) throws -> Void) throws {
        let document = try LoomCompiler.compile(source)
        for choice in ["default", "names"] {
            let app = LoomApplicationPage(id: "names", document: document, context: context(.light, choice), initialState: [:],
                                          frame: CGRect(origin: .zero, size: size), media: media, trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.startSources()
            host.updateNow()
            try body(app, host, choice)
        }
    }

    func testAControlThatDrawsOutsideItsFrameTakesClicksAsFarAsItsClipShowsIt() throws {
        final class Box: LoomNativeControl {
            let view: LoomPlatformView = LoomHostView(), inner = NSView(frame: CGRect(x: 0, y: -70, width: 40, height: 110)), drawsOutsideFrame = true
            init() { view.addSubview(inner); (view as? LoomHostView)?.clipsContent(false) }
            func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
        }
        let box = Box(), source = """
            VStack(spacing: 0) {
                Rect().fill(.accent).frame(width: 200, height: 40)
                ZStack(alignment: .topLeading) { Media("box").frame(width: 40, height: 40).margin(top: 60) }.frame(width: 200, height: 160, alignment: .topLeading).clip()
            }
            """
        try onBothPages(source, media: { _, _ in box }) { _, host, choice in
            func takes(_ y: CGFloat) -> Bool { host.hitTest(host.convert(CGPoint(x: 20, y: y), to: host.superview)) === box.inner }
            XCTAssertEqual([20, 35, 60, 95, 120, 150].map(takes), [false, false, true, true, true, false], choice)
        }
    }

    private static let longList = "ScrollView { VStack(spacing: 0) { for r in range(0, 40) key r { Rect().fill(.accent).frame(height: 40).fillWidth() } } }.id(\"list\").fillWidth().fillHeight()"

    func testATextThatLosesItsLayoutForAFrameLeavesNoPlainCopyBehind() throws {
        for transition in ["", ".contentTransition(\"textMorph\")", ".contentTransition(\"stream\")"] {
            try onBothPages("state message = []\nVStack { Text(spans: message).font(size: 11)\(transition) }.fillWidth().fillHeight()") { app, _, choice in
                let word = "12:45 \(UUID().uuidString)", note = choice + transition
                func give(_ id: String) throws {
                    let runs = Value.list([.record(["text": .string(word), "color": .string("#cc0000")])])
                    let layout = try XCTUnwrap(TextSystem.shapeSpans(LoomParsedSpans(LoomSpans.parse(runs)), font: FontSpec(size: 11), theme: .light, maxWidth: 180))
                    let generation = LoomHostText.shared.register(id, layout.withFixedColors())
                    app.set(["message": LoomHostText.spans(id: id, generation: generation, text: word)])
                }
                defer { LoomHostText.shared.unregister(word + "/new") }
                try give(word)
                let right = try pixels(app)
                LoomHostText.shared.unregister(word)
                app.update(context: context(.dark, choice), themeOnly: true)
                _ = try pixels(app)
                app.update(context: context(.light, choice), themeOnly: true)
                XCTAssertNotEqual(try pixels(app), right, note)
                try give(word + "/new")
                XCTAssertEqual(try pixels(app), right, note)
            }
        }
    }

    func testBothPagesRunAHandlerNowAndDrawWithTheNextUpdate() throws {
        try onBothPages("""
            state tall = 20
            state twice = 0
            on grow(by) { tall = tall + by twice = tall * 2 }
            VStack(spacing: 0) { Rect().fill(.accent).frame(width: 100, height: tall).id("card") }.fillWidth().fillHeight()
            """) { _, host, choice in
            let before = host.pageRect(id: "card")
            XCTAssertFalse(host.dispatch("absent"), choice)
            XCTAssertTrue(host.dispatch("grow", [.int(10)]), choice)
            XCTAssertTrue(host.dispatch("grow", [.int(10)]), choice)
            XCTAssertEqual(host.value(of: "twice"), .int(80), choice)
            XCTAssertEqual(before?.height, 20, choice)
            XCTAssertTrue(host.hasPendingUpdate, choice)
            host.updateNow()
            XCTAssertEqual(host.pageRect(id: "card")?.height, 40, choice)
            XCTAssertFalse(host.hasPendingUpdate, choice)
        }
    }

    func testBothPagesGiveTheHostedViewOfAnElement() throws {
        var slot: PageSlot?
        try onBothPages("HStack(spacing: 0) { Rect().frame(width: 30, height: 40).id(\"plain\") Media(\"native\").id(\"native\").frame(width: 60, height: 40) }.fillWidth()",
                        media: { _, _ in slot = PageSlot(); return slot }) { _, host, choice in
            XCTAssertTrue(try XCTUnwrap(host.nativeView(id: "native")) === slot?.view, choice)
            XCTAssertEqual(host.nativeView(id: "native")?.frame, host.pageRect(id: "native"), choice)
            XCTAssertNil(host.nativeView(id: "plain"), choice)
            XCTAssertNil(host.nativeView(id: ""), choice)
            XCTAssertNotNil(host.releaseNative(id: "native"), choice)
            XCTAssertNil(host.nativeView(id: "native"), choice)
        }
    }

    func testBothPagesLendAnElementAndHideItWhileItIsAway() throws {
        try onBothPages("""
            state wide = 40
            state present = true
            state round = 20
            VStack(spacing: 10) { if present { Rect().fill(.accent).cornerRadius(round).frame(width: 40, height: 40).id("photo") } Rect().fill(.separator).frame(width: wide, height: 20) }.fillWidth().fillHeight()
            """) { app, host, choice in
            let shown = try pixels(app), view = try XCTUnwrap(host.interactionView(id: "photo") as? LoomInteractionView, choice)
            XCTAssertNil(host.interactionView(id: "absent"), choice)
            XCTAssertTrue(host.interactionView(id: "photo") === view, choice)
            XCTAssertEqual(view.frame, host.pageRect(id: "photo"), choice)
            XCTAssertEqual(view.layer?.cornerRadius, 20, choice)
            XCTAssertTrue(view.superview === host, choice)
            let picture = try XCTUnwrap(view.elementSnapshot?.dataProvider?.data as Data?, choice)
            view.alphaValue = 0
            let hidden = try pixels(app)
            XCTAssertNotEqual(hidden, shown, choice)
            XCTAssertEqual(view.elementSnapshot?.dataProvider?.data as Data?, picture, choice)
            app.set(["wide": 80])
            host.updateNow()
            XCTAssertTrue(host.attachmentLayers(id: "photo").allSatisfy(\.isHidden), choice)
            app.set(["wide": 40])
            XCTAssertEqual(try pixels(app), hidden, choice)
            view.alphaValue = 1
            XCTAssertEqual(try pixels(app), shown, choice)
            host.setInteractionHidden(true, id: "photo")
            XCTAssertEqual(try pixels(app), hidden, choice)
            host.setInteractionHidden(false, id: "photo")
            XCTAssertEqual(try pixels(app), shown, choice)
            XCTAssertNil(view.superview, choice)
            host.setInteractionHidden(true, id: "photo")
            for isShown in [false, true] {
                app.set(["present": .bool(isShown)])
                host.updateNow()
            }
            XCTAssertEqual(try pixels(app), hidden, choice)
            app.set(["round": 4])
            XCTAssertEqual(try pixels(app), hidden, choice)
            app.set(["round": 20])
            host.setInteractionHidden(false, id: "photo")
            XCTAssertEqual(try pixels(app), shown, choice)
        }
    }

    func testBothPagesShowTheirNewPlaceAtOnceAfterAJump() throws {
        var pictures: [[Data]] = []
        try onBothPages("ScrollView { VStack(spacing: 10) { for r in range(0, 12) key r { Rect().fill(.accent).frame(width: 160, height: 50) } } }.fillWidth().fillHeight()") { app, host, _ in
            pictures.append(try [0, 90, 130].map { host.scrollPage(to: $0, animated: false); return try pixels(app) })
        }
        XCTAssertEqual(pictures[0], pictures[1])
        XCTAssertEqual(Set(pictures[1]).count, 3)
    }

    func testBothPagesPaintTheGradientOfTheirHost() throws {
        var pictures: [[Data]] = []
        try onBothPages("""
            state colored = true
            ScrollView { VStack(spacing: 10) { for r in range(0, 12) key r {
                if colored { Rect().gradient(space: "card", samples: 6).frame(width: 160, height: 50) } else { Rect().fill(.accent).frame(width: 160, height: 50) }
            } } }.fillWidth().fillHeight()
            """) { app, host, _ in
            var shown = [try pixels(app)]
            host.setGradientSpace("card", offset: 0) { CGColor(srgbRed: min(1, max(0, $0 / 300)), green: 0.5, blue: 0, alpha: 1) }
            shown.append(try pixels(app))
            host.scrollPage(to: 90, animated: false)
            shown.append(try pixels(app))
            host.setGradientSpace("card", offset: 90) { CGColor(srgbRed: 0, green: min(1, max(0, $0 / 300)), blue: 0.5, alpha: 1) }
            shown.append(try pixels(app))
            host.removeGradientSpace("card")
            shown.append(try pixels(app))
            app.set(["colored": false])
            shown.append(try pixels(app))
            pictures.append(shown)
        }
        for index in 0 ..< 6 { XCTAssertEqual(pictures[0][index], pictures[1][index], "\(index)") }
        XCTAssertEqual(Set(pictures[1]).count, 5)
        XCTAssertEqual(pictures[1][0], pictures[1][4])
    }

    func testBothPagesOfferTheirHostAWheelThatNothingScrolled() throws {
        for (source, untouched) in [("Rect().fill(.accent).fillWidth().fillHeight()", true), (Self.longList, false)] {
            try onBothPages(source) { _, host, choice in
                var heard: [NSEvent] = []
                host.onUnconsumedScrollWheel = { heard.append($0); return true }
                let wheel = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -30, wheel2: 0, wheel3: 0))
                wheel.location = CGPoint(x: -500, y: -500)
                let event = try XCTUnwrap(NSEvent(cgEvent: wheel))
                if let view = host as? LoomMacPageView { view.scrollWheel(with: event, at: CGPoint(x: 50, y: 50)) } else { host.scrollWheel(with: event) }
                XCTAssertEqual(heard.map { $0 === event }, untouched ? [true] : [], choice)
            }
        }
    }

    private func runFrames() {
        let kept = (LoomFrameClock.benchRate, LoomFrameClock.assumeVisible)
        (LoomFrameClock.benchRate, LoomFrameClock.assumeVisible) = (60, true)
        addTeardownBlock { (LoomFrameClock.benchRate, LoomFrameClock.assumeVisible) = kept }
    }

    func testBothPagesTellWhenTheirScrollHasLanded() throws {
        runFrames()
        try onBothPages(Self.longList) { _, host, choice in
            var ends: [String] = []
            func scroll(_ name: String, to y: CGFloat, animated: Bool) {
                host.scrollPage(to: y, animated: animated) { ends.append("\(name) \($0) \(Int(host.pageScroll?.scrollOffset.y ?? -1))") }
                host.updateNow()
            }
            func wait(_ count: Int) {
                let limit = Date(timeIntervalSinceNow: 5)
                while ends.count < count, Date() < limit { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
            }
            scroll("jump", to: 100, animated: false)
            wait(1)
            XCTAssertEqual(ends, ["jump true 100"], choice)
            scroll("far", to: 900, animated: true)
            XCTAssertEqual(ends.count, 1, choice)
            wait(2)
            XCTAssertEqual(ends.last, "far true 900", choice)
            scroll("over", to: 5000, animated: true)
            wait(3)
            XCTAssertEqual(ends.last, "over true 1400", choice)
            scroll("first", to: 0, animated: true)
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
            scroll("second", to: 700, animated: false)
            wait(5)
            XCTAssertEqual(ends.dropFirst(3).map { $0.components(separatedBy: " ").prefix(2).joined(separator: " ") }.sorted(), ["first false", "second true"], choice)
            XCTAssertEqual(host.pageScroll?.scrollOffset.y, 700, choice)
        }
    }

    func testAJumpInAWindowNobodySeesStillArrives() throws {
        try onBothPages(Self.longList) { _, host, choice in
            XCTAssertFalse(host.window?.occlusionState.contains(.visible) ?? true)
            var ends: [Bool] = []
            host.scrollPage(to: 900, animated: true) { ends.append($0) }
            host.updateNow()
            let limit = Date(timeIntervalSinceNow: 5)
            while ends.isEmpty, Date() < limit { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
            XCTAssertEqual(ends, [true], choice)
            XCTAssertEqual(host.pageScroll?.scrollOffset.y, 900, choice)
        }
    }

    func testBothPagesJumpToARowOnTheirOwnCurveAndAnswerOnce() throws {
        runFrames()
        try onBothPages("""
            state rows = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20]
            ScrollView { List(spacing: 0) { for r in rows key r { Rect().fill(.accent).frame(height: 50).fillWidth() } } }.fillWidth().fillHeight().id("feed")
            """) { _, host, choice in
            var ends: [String] = []
            func jump(_ name: String, to y: CGFloat, row: Int? = nil, duration: Double = 0.1) {
                host.jumpRows(in: "feed", to: y, position: row.map { LoomScrollPosition(key: .int($0), offset: 20) }, duration: duration, timing: .named("linear")) { ends.append("\(name) \($0)") }
                host.updateNow()
            }
            func wait(_ count: Int) {
                let limit = Date(timeIntervalSinceNow: 5)
                while ends.count < count, Date() < limit { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
            }
            jump("row", to: 0, row: 6)
            XCTAssertEqual(host.shownScroll(in: "feed")?.jumps, true, choice)
            wait(1)
            XCTAssertEqual(host.rowViewport(in: "feed")?.offset, 230, choice)
            XCTAssertEqual(host.shownScroll(in: "feed")?.jumps, false, choice)
            jump("first", to: 400, duration: 5)
            jump("second", to: 300)
            wait(3)
            XCTAssertEqual(host.rowViewport(in: "feed")?.offset, 300, choice)
            jump("still", to: 0, row: 9, duration: 0)
            XCTAssertEqual(host.rowViewport(in: "feed")?.offset, 380, choice)
            jump("there", to: 380)
            jump("stopped", to: 700, duration: 5)
            host.stopScroll(in: "feed")
            host.updateNow()
            wait(6)
            XCTAssertEqual(ends, ["row true", "first false", "second true", "still true", "there true", "stopped false"], choice)
            XCTAssertLessThan(host.rowViewport(in: "feed")?.offset ?? 700, 700, choice)
        }
    }

    func testBothPagesTellEveryScrollThatMovesByItsName() throws {
        runFrames()
        try onBothPages("""
            ZStack {
                ScrollView { VStack(spacing: 0) {
                    ScrollView(.horizontal) { HStack(spacing: 0) { for i in range(6) key i { Rect().frame(width: 90, height: 40) } } }.frame(height: 40).fillWidth().id("strip")
                    for r in range(40) key r { Rect().frame(height: 40).fillWidth() }
                } }.fillWidth().fillHeight().id("feed")
            }.fillWidth().fillHeight()
            """) { _, host, choice in
            var seen: [CGFloat] = []
            let stop = host.followScrolls { [weak host] in
                if let y = host?.scrollView("feed")?.scrollOffset.y, y != seen.last { seen.append(y) }
            }
            XCTAssertEqual(host.scrollView("strip")?.contentSize.width, 540, choice)
            XCTAssertEqual(host.scrollView("strip")?.scrollOffset.x, 0, choice)
            XCTAssertNil(host.scrollView("missing"), choice)
            host.scrollRows(in: "feed", to: 120, animated: false)
            XCTAssertEqual(seen.last, 120, choice)
            XCTAssertEqual(host.shownScroll(in: "feed")?.offset, 120, choice)
            XCTAssertEqual(host.shownScroll(in: "feed")?.glides, false, choice)
            host.scrollRows(in: "feed", to: 900, animated: true)
            let limit = Date(timeIntervalSinceNow: 5)
            while host.shownScroll(in: "feed")?.offset != 900, Date() < limit { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
            XCTAssertEqual(host.shownScroll(in: "feed")?.offset, 900, choice)
            XCTAssertEqual(seen.last, 900, choice)
            stop()
            host.scrollRows(in: "feed", to: 300, animated: false)
            XCTAssertEqual(seen.last, 900, choice)
        }
    }


    func testBothPagesHoldARowForOneUpdateAndKeepNewRowsQuiet() throws {
        try onBothPages("""
            state rows = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
            ScrollView { List(spacing: 0) { for r in rows key r { Rect().fill(.accent).frame(height: 50).fillWidth().transition("fade/5") }.rowHeight(50) } }.fillWidth().fillHeight().id("feed")
            """) { app, host, choice in
            host.scrollRows(in: "feed", to: 110, animated: false)
            let place = try XCTUnwrap(host.rowPosition(in: "feed"))
            XCTAssertEqual(place.key, .int(3), choice)
            host.holdRows(in: "feed", at: place, once: true, updatesNow: false)
            XCTAssertEqual(host.scrollView("feed")?.scrollOffset.y, 110, choice)
            app.set(["rows": .list((-1 ..< 13).map { .int($0) })])
            host.updateQuietly()
            XCTAssertEqual(host.scrollView("feed")?.scrollOffset.y, 210, choice)
            let settled = try pixels(app)
            app.set(["rows": .list((-3 ..< 13).map { .int($0) })])
            host.updateQuietly()
            XCTAssertEqual(host.scrollView("feed")?.scrollOffset.y, 310, choice)
            XCTAssertEqual(try pixels(app), settled, choice)
        }
    }

    func testBothPagesNameTheLinkUnderThePointer() throws {
        try onBothPages("""
            VStack(spacing: 0, alignment: .leading) {
                VStack { Text(spans: [["text": "Read "], ["text": "the guide", "link": "guide"]]).id("text") }.onLink { emit("open", url) }
                Text("Plain").id("plain")
            }.fillWidth().fillHeight()
            """) { _, host, choice in
            let text = try XCTUnwrap(host.pageRect(id: "text")), plain = try XCTUnwrap(host.pageRect(id: "plain"))
            XCTAssertEqual(host.linkTarget(at: CGPoint(x: text.maxX - 10, y: text.midY)), "guide", choice)
            XCTAssertNil(host.linkTarget(at: CGPoint(x: text.minX + 5, y: text.midY)), choice)
            XCTAssertNil(host.linkTarget(at: CGPoint(x: plain.minX + 5, y: plain.midY)), choice)
        }
    }

    func testADirectPageTellsThePhasesOfALiveScroll() throws {
        runFrames()
        let document = try LoomCompiler.compile("on liveScroll(phase, y, id, t) { emit(\"live\", phase, y, id) }\n" + Self.longList)
        let app = LoomApplicationPage(id: "live", document: document, context: context(.light, "live"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        var phases: [String] = []
        app.onEvent = { _, values in phases.append(values.first?.asString ?? "") }
        app.startSources()
        host.updateNow()
        host.scrollPage(to: 100, animated: false)
        host.updateNow()
        XCTAssertEqual(phases, [])
        for (distance, step) in [(Int32(0), CGScrollPhase.began), (-20, .changed), (-20, .changed), (0, .ended)] {
            let wheel = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: distance, wheel2: 0, wheel3: 0))
            wheel.location = CGPoint(x: -500, y: -500)
            wheel.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(step.rawValue))
            host.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: wheel)))
            host.updateNow()
            XCTAssertEqual(host.shownScroll(in: "list")?.touched, step != .ended)
        }
        let limit = Date(timeIntervalSinceNow: 5)
        while phases.last != "ended", Date() < limit { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertEqual(phases.first, "began")
        XCTAssertTrue(phases.contains("changed"))
        XCTAssertEqual(phases.last, "ended")
        XCTAssertEqual(phases.filter { $0 != "changed" }.count, 2)
    }

    func testRowsAndTheirHostedViewsScrolledByTheWheelStandWhereAnOpenedPageShowsThem() throws {
        final class Box: LoomHostedControl {
            var updates = 0
            init() {
                super.init(NSView())
                view.wantsLayer = true
                view.layer?.backgroundColor = NSColor.systemRed.cgColor
            }
            override func update(_ element: Element, theme: LoomTheme, animated: Bool) { updates += 1 }
        }
        let document = try LoomCompiler.compile("""
            ScrollView { List(spacing: 0) { for row in range(40) key row {
                ZStack(alignment: .topLeading) {
                    Rect().fill("#3388cc").frame(width: 160, height: 90)
                    VStack { Media("film").id("film" + str(row)).frame(width: 60, height: 40) }.frame(width: 50, height: 30).cornerRadius(8).clip().margin(leading: 20, top: 15)
                    Rect().fill("#20c040").frame(width: 10 + row * 3, height: 12).offset(x: 20, y: 60)
                }.frame(height: 120).fillWidth()
            } } }.id("list").scrollIndicators(false).fillWidth().fillHeight()
            """)
        let frame = CGRect(x: 0, y: 0, width: 200, height: 300)
        func open(_ use: (LoomMacPageView, [Box], () throws -> Data) throws -> Void) throws {
            var boxes: [Box] = []
            let app = LoomApplicationPage(id: "rows", document: document, context: context(.light, "rows"), initialState: [:], frame: frame,
                                          media: { _, _ in boxes.append(Box()); return boxes[boxes.count - 1] }, trust: .app)
            let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(frame, host)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            try use(host, boxes) {
                let layer = try XCTUnwrap(host.layer)
                return try XCTUnwrap(LoomLayerSnapshot.image(of: layer.sublayers ?? [], in: layer.bounds, relativeTo: layer, scale: 1)?.dataProvider?.data as Data?)
            }
        }
        var shown: [CGFloat: Data] = [:]
        try open { host, boxes, picture in
            for step in 0 ..< 24 {
                let updates = boxes.map(\.updates)
                host.scrollWheel(with: wheel(dy: step < 16 ? -25 : 40, phase: step == 0 ? 1 : 2))
                host.updateNow()
                XCTAssertEqual(updates, boxes.map(\.updates), "step \(step)")
                let y = try XCTUnwrap(host.pageScroll?.scrollOffset.y)
                shown[y] = try picture()
            }
        }
        XCTAssertGreaterThan(shown.count, 16)
        for (y, picture) in shown {
            try open { host, _, fresh in
                host.scrollPage(to: y, animated: false)
                host.updateNow()
                XCTAssertEqual(try fresh(), picture, "at \(y)")
            }
        }
    }

    func testPicturesAreShownAfterThePageGrowsTheirHostIsReplacedOrAPassFails() throws {
        final class Frames: LoomFrameSource {
            func open(_ key: String, reply: @escaping @Sendable (LoomFrameInfo?) -> Void) { reply(.init(width: 8, height: 8, frames: 1, rate: 30)) }
            func frames(_ key: String, first: Int, count: Int, step: Int, width: Int, height: Int, reply: @escaping @Sendable (LoomFrameBytes?) -> Void) {
                reply(.init(rowBytes: width * 4, data: Array(repeating: 255, count: width * height * count * 4)))
            }
            func close(_ key: String) {}
        }
        let old = LoomFrames.source, source = Frames()
        defer { LoomFrames.source = old }
        LoomFrames.source = source
        for content in ["VStack(spacing: 0) { %@ }", "ScrollView { VStack(spacing: 0) { %@ } }.fillWidth().fillHeight()"] {
            let rows = (0 ..< 4).map { "ZStack { Media(\"frames:icon\($0):still\").frame(width: 20, height: 20) }.frame(height: 60).matchedGeometry(\"card\($0)\")" }.joined(separator: "; ")
            let app = LoomApplicationPage(id: "icons", document: try LoomCompiler.compile(content.replacingOccurrences(of: "%@", with: rows)), context: context(.light, "icons"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 200, height: 70), media: { _, _ in nil }, trust: .app)
            let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(CGRect(x: 0, y: 0, width: 200, height: 300), host)
            defer { app.page?.close(); window.close() }
            func shown(_ when: String) {
                host.updateNow()
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.2))
                let icons = host.slots.mounts.values.compactMap { $0.element.renderObject as? LoomFramesLayer }.filter { $0.layer.superlayer != nil && $0.layer.contents != nil }
                XCTAssertEqual([icons.count, host.slots.mounts.count], [4, 4], "\(content) \(when)")
            }
            app.startSources()
            host.setFrameSize(CGSize(width: 200, height: 70))
            host.updateNow()
            host.setFrameSize(CGSize(width: 200, height: 300))
            shown("after it grew")
            host.media = { _, _ in nil }
            shown("with another host")
            host.display.setValue(false, forKey: "enabled")
            host.needsLayout = true
            host.updateNow()
            host.display.setValue(true, forKey: "enabled")
            host.needsLayout = true
            shown("after a pass that failed")
        }
    }

    func testADirectPageCanBeAnElementOfAnotherAccessibilityTree() throws {
        let app = LoomApplicationPage(id: "spoken", document: try LoomCompiler.compile("Text(\"Row\")"), context: context(.light, "spoken"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 100, height: 40), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), outer = NSBox(frame: host.frame), other = NSBox(frame: host.frame)
        let window = self.window(host.frame, outer)
        defer { app.page?.close(); window.close() }
        outer.addSubview(host)
        app.startSources()
        host.updateNow()
        XCTAssertFalse(host.isAccessibilityElement())
        for _ in 0 ..< 2 {
            host.setAccessibilityElement(true)
            host.setAccessibilityParent(other)
            host.setAccessibilityRole(.group)
            XCTAssertTrue(host.isAccessibilityElement())
            XCTAssertTrue(host.accessibilityParent() as AnyObject? === other)
            XCTAssertEqual(host.accessibilityRole(), .group)
            XCTAssertEqual(host.accessibilityChildren()?.count, 1)
            host.setAccessibilityElement(false)
            host.setAccessibilityParent(outer)
            XCTAssertFalse(host.isAccessibilityElement())
            XCTAssertTrue(host.accessibilityParent() as AnyObject? === outer)
        }
    }

    func testAHostChoosesThePointerOverItsOwnEdges() throws {
        let document = try LoomCompiler.compile("state name = \"\"\nHStack(spacing: 0) { Rect().fill(.accent).frame(width: 80, height: 40); Text(\"[Terms of Service](https://telegram.org/tos)\").markdown().frame(width: 120); TextField(\"Name\", text: $name).frame(width: 80, height: 40) }")
        for choice in ["default", "edges"] {
            let app = LoomApplicationPage(id: "edges", document: document, context: context(.light, choice), initialState: [:], frame: CGRect(x: 0, y: 0, width: 280, height: 40), trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            defer { app.page?.close(); window.close(); NSCursor.arrow.set() }
            app.startSources()
            host.updateNow()
            host.pointerCursor = { $0.x < 10 ? .resizeLeftRight : nil }
            func move(_ kind: NSEvent.EventType, _ x: CGFloat) throws -> NSCursor {
                if kind == .mouseExited {
                    host.mouseExited(with: try XCTUnwrap(NSEvent.enterExitEvent(with: kind, location: CGPoint(x: x, y: 20), modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber,
                                                                               context: nil, eventNumber: 1, trackingNumber: 0, userData: nil)))
                } else {
                    host.mouseMoved(with: try XCTUnwrap(NSEvent.mouseEvent(with: kind, location: CGPoint(x: x, y: 20), modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber,
                                                                          context: nil, eventNumber: 1, clickCount: 0, pressure: 0)))
                }
                return NSCursor.current
            }
            let edges: [(CGFloat, NSCursor)] = [(5, .resizeLeftRight), (40, .arrow), (5, .resizeLeftRight), (-5, .arrow)]
            let inside: [(CGFloat, NSCursor)] = [(140, .pointingHand), (40, .arrow), (240, .iBeam), (40, .arrow), (140, .pointingHand), (-5, .arrow)]
            for (x, cursor) in edges + inside { XCTAssertTrue(try move(x < 0 ? .mouseExited : .mouseMoved, x) === cursor, "\(choice) \(x)") }
        }
    }

    func testAPageUnderAnotherViewDoesNotHover() throws {
        let document = try LoomCompiler.compile("""
            state hovered = false
            Rect().fill(.accent).frame(width: 80, height: 40).onHover { hovered = hovering }
            """)
        for choice in ["default", "hover"] {
            let app = LoomApplicationPage(id: "hover", document: document, context: context(.light, choice), initialState: [:], frame: CGRect(x: 0, y: 0, width: 80, height: 40), trust: .app)
            let host = try XCTUnwrap(app.platformView), root = NSView(frame: host.frame), cover = NSView(frame: host.frame)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            root.addSubview(host)
            let window = self.window(host.frame, root)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            var seen: [LoomApp.Value?] = []
            for (covered, time) in [(false, 1.0), (true, 2), (false, 3)] {
                if covered { root.addSubview(cover) } else { cover.removeFromSuperview() }
                host.mouseMoved(with: try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: CGPoint(x: 40, y: 20), modifierFlags: [], timestamp: time,
                                                                      windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 0, pressure: 0)))
                host.updateNow()
                seen.append(app.value(of: "hovered"))
            }
            XCTAssertEqual(seen, [.bool(true), .bool(false), .bool(true)], choice)
        }
    }

    func testAnInactiveWindowPausesTheDirectPageAndAMenuKnowsItsEvent() throws {
        let host = LoomLibrary(name: "host", summary: "", functions: [LoomFunction("menu", [], kind: .action, summary: "")])
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries([host]))
        let document = try LoomCompiler.compile("""
            import host
            HStack(spacing: 0) {
                Circle().fill(.accent).frame(width: 40, height: 40).keyframes(scale: [1, 0.5], duration: 1, repeat: true).id("dot")
                Rect().fill(.accent).frame(width: 40, height: 40).onMenu { host.menu() }
            }
            """, libraries: libraries)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        context.platform.directPage = "pause"
        var events: [NSEvent?] = []
        libraries.implementAction("host.menu") { _, call in events.append((call.origin as? any LoomPageView)?.menuEvent) }
        let app = LoomApplicationPage(id: "pause", document: document, context: context, initialState: [:], frame: CGRect(x: 0, y: 0, width: 80, height: 40), trust: .app)
        let view = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = self.window(view.frame, view)
        defer { app.page?.close(); window.close() }
        app.startSources()
        view.updateNow()
        func held() -> Bool {
            var layers = [view.layer], paused = false
            while let layer = layers.popLast() as? CALayer { paused = paused || layer.speed == 0; layers += layer.sublayers ?? [] }
            return paused
        }
        func loops(_ layer: CALayer) -> Bool { layer.animationKeys()?.isEmpty == false || layer.sublayers?.contains(where: loops) == true }
        let deadline = Date().addingTimeInterval(2)
        while !loops(try XCTUnwrap(view.layer)), Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.02)); view.needsLayout = true; view.updateNow() }
        XCTAssertTrue(loops(try XCTUnwrap(view.layer)))
        XCTAssertFalse(window.isKeyWindow)
        XCTAssertFalse(held())
        view.pausesWhenInactive = true
        XCTAssertTrue(held())
        view.pausesWhenInactive = false
        XCTAssertFalse(held())
        let press = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: CGPoint(x: 60, y: 20), modifierFlags: [], timestamp: 1,
                                                     windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        view.rightMouseDown(with: press)
        XCTAssertEqual(events, [press])
        XCTAssertNil(view.menuEvent)
    }

    private func plays(_ key: String, in layer: CALayer) -> [(layer: CALayer, play: CAAnimation)] {
        let own = [layer, layer.mask].compactMap { $0?.animation(forKey: key).map { (layer, $0) } }
        return own + (layer.sublayers ?? []).flatMap { plays(key, in: $0) }
    }

    private func awaitPlays(_ key: String, of host: any LoomPageView) throws -> [(layer: CALayer, play: CAAnimation)] {
        let layer = try XCTUnwrap(host.layer), deadline = Date().addingTimeInterval(2)
        while plays(key, in: layer).isEmpty, Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            host.needsLayout = true
            host.updateNow()
        }
        let found = plays(key, in: layer)
        XCTAssertEqual(found.count, 1)
        return found
    }

    func testAPageInsideALayerWithItsOwnClockRevealsItsTextNow() throws {
        let document = try LoomCompiler.compile(#"VStack { Text(spans: [["text": "hello world"]]).keyframes(reveal: [0, 11], duration: 5) }.fillWidth().fillHeight()"#)
        for original in [true, false] {
            let app = LoomApplicationPage(id: "reveal", document: document, context: context(.light, original ? nil : "reveal"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 120, height: 40), trust: .app)
            defer { app.page?.close() }
            let layer = try XCTUnwrap(app.platformView.layer)
            layer.timeOffset = 100
            app.startSources()
            app.platformView.updateNow()
            for (owner, play) in try awaitPlays("loom.kf.reveal", of: app.platformView) {
                XCTAssertEqual(play.beginTime, owner.convertTime(CACurrentMediaTime(), from: nil), accuracy: 3, "\(original)")
            }
        }
    }

    func testALayerThatWasPausedLendsItsClockToNoOtherView() throws {
        let document = try LoomCompiler.compile("""
            state turn = 0
            VStack {
                if turn == 0 { Rect().fill(.accent).frame(width: 30, height: 10).keyframes(opacity: [1, 0.2], duration: 1, repeat: true) }
                if turn == 1 { Rect().fill(.accent).frame(width: 30, height: 10).keyframes(opacity: [1, 0.2], duration: 9, delay: 5) }
            }.fillWidth().fillHeight()
            """)
        let app = LoomApplicationPage(id: "clock", document: document, context: context(.light, "clock"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 100, height: 40), trust: .app)
        let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host), layer = try XCTUnwrap(host.layer)
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.updateNow()
        _ = try awaitPlays("opacity", of: host)
        host.pausesWhenInactive = true
        RunLoop.main.run(until: Date().addingTimeInterval(1))
        host.pausesWhenInactive = false
        app.set(["turn": 2])
        host.updateNow()
        XCTAssertTrue(plays("opacity", in: layer).isEmpty)
        app.set(["turn": 1])
        host.updateNow()
        for (owner, play) in try awaitPlays("opacity", of: host) {
            XCTAssertEqual(play.beginTime - owner.convertTime(CACurrentMediaTime(), from: nil), 5, accuracy: 0.5)
        }
    }

    func testHostsTakePressesFromBothPages() throws {
        let document = try LoomCompiler.compile("""
            state taps = 0
            state moved = 0.0
            Rect().fill(.accent).frame(width: 80, height: 40).onTap { taps += 1 }.onDrag { moved = dx }
            """)
        var answers: [[LoomApp.Value?]] = []
        for choice in ["default", "presses"] {
            let app = LoomApplicationPage(id: "presses", document: document, context: context(.light, choice), initialState: [:], frame: CGRect(x: 0, y: 0, width: 80, height: 40), trust: .app)
            let host = try XCTUnwrap(app.platformView), root = NSView(frame: host.frame)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            root.addSubview(host)
            let window = self.window(host.frame, root)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            var time = 1.0, taken: [NSEvent.EventType] = []
            func send(_ kind: NSEvent.EventType, _ x: CGFloat) throws {
                time += 0.02
                let event = try XCTUnwrap(NSEvent.mouseEvent(with: kind, location: CGPoint(x: x, y: 20), modifierFlags: [], timestamp: time,
                                                             windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
                switch kind {
                case .leftMouseDown: host.mouseDown(with: event)
                case .leftMouseDragged: host.mouseDragged(with: event)
                case .leftMouseUp: host.mouseUp(with: event)
                default: host.rightMouseDown(with: event)
                }
                host.updateNow()
            }
            func press(to x: CGFloat) throws {
                try send(.leftMouseDown, 20)
                try send(.leftMouseDragged, x)
                try send(.leftMouseUp, x)
            }
            (host.onHostPrimaryPointer, host.onHostSecondaryPointer) = ({ event, _ in taken.append(event.type); return true }, { event, _ in taken.append(event.type); return true })
            try press(to: 60)
            try send(.rightMouseDown, 20)
            XCTAssertEqual(taken, [.leftMouseDown, .leftMouseDragged, .leftMouseUp, .rightMouseDown], choice)
            var answer = [app.value(of: "taps"), app.value(of: "moved")]
            (host.onHostPrimaryPointer, host.onHostSecondaryPointer) = (nil, nil)
            host.dragThreshold = 30
            try press(to: 30)
            answer += [app.value(of: "taps"), app.value(of: "moved")]
            host.dragThreshold = 2
            try press(to: 60)
            answer += [app.value(of: "taps"), app.value(of: "moved")]
            answers.append(answer)
            XCTAssertTrue(root.hitTest(CGPoint(x: 20, y: 20)) === host, choice)
            host.hostHitTest = { point, usual in point.x < 40 ? usual() : nil }
            XCTAssertTrue(root.hitTest(CGPoint(x: 20, y: 20)) === host, choice)
            XCTAssertTrue(root.hitTest(CGPoint(x: 60, y: 20)) === root, choice)
            host.horizontalScrollClaim = { $0.x < 40 }
            XCTAssertEqual([20.0, 60].map { (host as? any LoomHorizontalScrollConsumer)?.consumesHorizontalScroll(atWindowPoint: CGPoint(x: $0, y: 20)) }, [true, false], choice)
        }
        XCTAssertEqual(answers[0], answers[1])
        XCTAssertEqual(Array(answers[0].prefix(2)), [.int(0), .double(0)])
    }

    func testAControlClickOpensTheMenuOfBothPagesAndNeverTaps() throws {
        let document = try LoomCompiler.compile("""
            state taps = 0
            state menus = 0
            state moved = 0.0
            Rect().fill(.accent).frame(width: 80, height: 40).onTap { taps += 1 }.onDrag { moved = dx }.onMenu { menus += 1 }
            """)
        for choice in ["default", "control"] {
            let app = LoomApplicationPage(id: "control", document: document, context: context(.light, choice), initialState: [:], frame: CGRect(x: 0, y: 0, width: 80, height: 40), trust: .app)
            app.onFailure = { XCTFail(String(describing: $0)) }
            let host = try XCTUnwrap(app.platformView), root = MenuParent(frame: host.frame), window = self.window(host.frame, root)
            root.addSubview(host)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            var time = 1.0
            func send(_ kind: NSEvent.EventType, _ x: CGFloat, _ flags: NSEvent.ModifierFlags, _ clicks: Int) throws {
                time += 0.02
                let event = try XCTUnwrap(NSEvent.mouseEvent(with: kind, location: CGPoint(x: x, y: 20), modifierFlags: flags, timestamp: time,
                                                             windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: clicks, pressure: 1))
                switch kind {
                case .leftMouseDown: host.mouseDown(with: event)
                case .leftMouseDragged: host.mouseDragged(with: event)
                default: host.mouseUp(with: event)
                }
                host.updateNow()
            }
            func counts() -> [LoomApp.Value?] { ["menus", "taps", "moved"].map { app.value(of: $0) } }
            try send(.leftMouseDown, 20, .control, 1)
            XCTAssertEqual(counts(), [.int(1), .int(0), .double(0)], choice)
            try send(.leftMouseUp, 20, .control, 1)
            try send(.leftMouseDown, 20, .control, 2)
            try send(.leftMouseUp, 20, .control, 2)
            XCTAssertEqual(counts(), [.int(1), .int(0), .double(0)], choice)
            try send(.leftMouseDown, 20, .control, 1)
            try send(.leftMouseDragged, 60, .control, 1)
            try send(.leftMouseUp, 60, [], 1)
            XCTAssertEqual(counts(), [.int(2), .int(0), .double(0)], choice)
            try send(.leftMouseDown, 20, [], 1)
            try send(.leftMouseUp, 20, [], 1)
            XCTAssertEqual(counts(), [.int(2), .int(1), .double(0)], choice)
            var asked: [NSEvent.EventType] = [], takes = false
            host.onHostPrimaryPointer = { event, _ in asked.append(event.type); return takes }
            host.onHostSecondaryPointer = { _, _ in XCTFail(choice); return true }
            for menus in [3, 3] {
                try send(.leftMouseDown, 20, .control, 1)
                try send(.leftMouseUp, 20, .control, 1)
                XCTAssertEqual(counts(), [.int(menus), .int(1), .double(0)], choice)
                takes = true
            }
            XCTAssertEqual(asked, [.leftMouseDown, .leftMouseUp, .leftMouseDown, .leftMouseUp], choice)
            (host.onHostPrimaryPointer, host.onHostSecondaryPointer) = (nil, nil)
            try send(.leftMouseDown, 20, [], 1)
            try send(.leftMouseDown, 20, .control, 1)
            try send(.leftMouseUp, 20, [], 1)
            XCTAssertEqual(counts(), [.int(4), .int(1), .double(0)], choice)
            XCTAssertEqual(root.clicks, 0, choice)
        }
    }

    private final class MenuParent: NSView {
        var clicks = 0
        override func rightMouseDown(with event: NSEvent) { clicks += 1 }
    }

    func testAControlClickPutsTheCaretOnlyIntoAFieldThatTakesThePress() throws {
        let document = try LoomCompiler.compile("""
            state name = ""
            state query = ""
            state menus = 0
            state taps = 0
            VStack(spacing: 0) {
                TextField("Name", text: $name).id("name").frame(width: 200, height: 40)
                SearchField("Search", text: $query).id("search").frame(width: 200, height: 40)
                ZStack {
                    TextField("Covered", text: $name).frame(width: 200, height: 40)
                    Rect().fill(.accent).frame(width: 200, height: 40).onTap { taps += 1 }
                }
                HStack { TextField("Disabled", text: $name).frame(width: 200, height: 40).disabled(true) }.onTap { taps += 1 }
            }.onMenu { menus += 1 }
            """)
        let app = LoomApplicationPage(id: "fields", document: document, context: context(.light, "fields"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 160), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.updateNow()
        for (id, y, menus) in [("name", 140.0, 0), ("search", 100, 0), ("search", 60, 1), ("search", 20, 2)] {
            for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                let event = try XCTUnwrap(NSEvent.mouseEvent(with: kind, location: CGPoint(x: 60, y: y), modifierFlags: .control, timestamp: 1,
                                                             windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
                if kind == .leftMouseDown { host.mouseDown(with: event) } else { host.mouseUp(with: event) }
            }
            host.updateNow()
            XCTAssertEqual(host.focusedFieldId, id)
            XCTAssertEqual([app.value(of: "menus"), app.value(of: "taps")], [.int(menus), .int(0)], "\(y)")
        }
    }

    func testTheMenuOfAFieldOpensOnlyOverThatField() throws {
        let document = try LoomCompiler.compile("""
            state name = "alpha"
            state menus = 0
            VStack(spacing: 0) {
                ZStack(alignment: .trailing) {
                    TextField("Name", text: $name).id("name").frame(width: 200, height: 40)
                    Rect().fill(.accent).frame(width: 40, height: 40).onTap { }
                }.onMenu { menus += 1 }
                Rect().fill(.accent).frame(width: 200, height: 40).onMenu { menus += 1 }
                Rect().fill(.accent).frame(width: 200, height: 40)
                TextField("Other", text: $name).frame(width: 200, height: 40)
                ScrollView {
                    VStack(spacing: 0) {
                        Rect().frame(width: 200, height: 60)
                        SearchField("Search", text: $name).id("search").frame(width: 200, height: 40)
                    }
                }.frame(width: 200, height: 40).onMenu { menus += 1 }
            }
            """)
        let app = LoomApplicationPage(id: "menus", document: document, context: context(.light, "menus"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        XCTAssertTrue(host.reveal(id: "search", animated: false, flash: false))
        for (id, places) in [("name", [(60.0, 180.0, true, false), (180, 180, false, true), (60, 140, false, true), (60, 100, false, false), (60, 60, false, false), (60, 20, false, true)]),
                             ("search", [(60, 180, false, true), (60, 20, true, false)])] {
            XCTAssertTrue(host.focusField(id: id, selectAll: false))
            host.updateNow()
            for (x, y, isField, isRow) in places {
                let event = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: CGPoint(x: x, y: y), modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
                XCTAssertEqual(host.menu(for: event) != nil, isField, "\(id) \(x) \(y)")
                XCTAssertEqual(host.opensMenu(event), isRow, "\(id) \(x) \(y)")
            }
        }
        host.updateNow()
        XCTAssertEqual(app.value(of: "menus"), .int(4))
    }

    @available(macOS 15.0, *)
    func testTheKeyboardOpensTheMenuOfTheFieldInUseWhereverItIs() throws {
        let document = try LoomCompiler.compile("""
            state name = "alpha"
            VStack(spacing: 0) {
                ZStack {
                    TextField("Name", text: $name).id("name").frame(width: 200, height: 40)
                    Rect().fill(.accent).frame(width: 200, height: 40).onTap { }
                }
                Rect().fill(.accent).frame(width: 200, height: 160)
            }
            """)
        let app = LoomApplicationPage(id: "keyboard", document: document, context: context(.light, "keyboard"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        let click = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: CGPoint(x: 100, y: 100), modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        let method = try XCTUnwrap(class_getInstanceMethod(NSView.self, #selector(NSView.showContextMenuForSelection(_:)))), original = method_getImplementation(method)
        var menus: [Bool] = []
        let show: @convention(block) (NSView, Any?) -> Void = { view, _ in menus.append(view.menu(for: click) != nil) }
        method_setImplementation(method, imp_implementationWithBlock(show))
        defer { method_setImplementation(method, original) }
        XCTAssertTrue(host.focusField(id: "name", selectAll: true))
        host.updateNow()
        host.showContextMenuForSelection(nil)
        XCTAssertNil(host.menu(for: click))
        host.keyDown(with: try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)))
        host.updateNow()
        host.showContextMenuForSelection(nil)
        XCTAssertNil(host.menu(for: click))
        XCTAssertEqual(menus, [true, false])
    }

    func testARightClickAfterAWheelStepMeetsTheRowThatCameUnderThePointer() throws {
        let document = try LoomCompiler.compile("""
            state name = "alpha"
            state menus = 0
            ScrollView {
                VStack(spacing: 0) {
                    Rect().fill(.accent).frame(width: 200, height: 40)
                    TextField("Name", text: $name).id("name").frame(width: 200, height: 40).onMenu { menus += 1 }
                    Rect().fill(.accent).frame(width: 200, height: 40).onMenu { menus += 1 }
                    Rect().fill(.accent).frame(width: 200, height: 80)
                }
            }.fillWidth().fillHeight()
            """)
        let app = LoomApplicationPage(id: "menus", document: document, context: context(.light, "menus"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 120), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        XCTAssertTrue(host.focusField(id: "name", selectAll: false))
        host.updateNow()
        func menus(_ y: CGFloat) throws -> [Bool] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: CGPoint(x: 60, y: y), modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
            return [host.menu(for: event) != nil, host.opensMenu(event)]
        }
        XCTAssertEqual(try [100, 60, 20].map(menus), [[false, false], [true, false], [false, true]])
        let wheel = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -40, wheel2: 0, wheel3: 0))
        wheel.location = CGPoint(x: -500, y: -500)
        host.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: wheel)))
        for _ in 0 ..< 2 {
            XCTAssertEqual(try [100, 60, 20].map(menus), [[true, false], [false, true], [false, false]])
            host.updateNow()
        }
        XCTAssertEqual(app.value(of: "menus"), .int(3))
    }

    func testAControlClickBesideAKeyEntryDragsNoSelectionAndInsideItIsAPress() throws {
        let document = try LoomCompiler.compile("""
            state edits = []
            state menus = 0
            VStack(spacing: 0) {
                KeyEntry(text: "one two", selection: [0, 0]).frame(width: 200, height: 40).onChange { if newValue.kind != "focus" { edits = edits + [newValue.kind] } }
                Rect().fill(.accent).frame(width: 200, height: 40)
            }.onMenu { menus += 1 }
            """)
        let app = LoomApplicationPage(id: "entry", document: document, context: context(.light, "entry"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.updateNow()
        func send(_ kind: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat, _ flags: NSEvent.ModifierFlags) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: kind, location: CGPoint(x: x, y: y), modifierFlags: flags, timestamp: 1, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        }
        for (y, flags, edits, menus) in [(60.0, NSEvent.ModifierFlags(), ["click", "drag"], 0), (20, .control, ["click", "drag"], 1), (60, .control, ["click", "drag", "click", "drag"], 1)] {
            host.mouseDown(with: try send(.leftMouseDown, 20, y, flags))
            host.mouseDragged(with: try send(.leftMouseDragged, 90, y, flags))
            host.mouseUp(with: try send(.leftMouseUp, 90, y, flags))
            host.updateNow()
            XCTAssertEqual([app.value(of: "edits"), app.value(of: "menus")], [.list(edits.map(Value.string)), .int(menus)], "\(y)")
        }
    }


    func testAHostTakesAHeldPressAndAFocusFromBothPagesAndFindsTheirParts() throws {
        let document = try LoomCompiler.compile("""
            state taps = 0
            state holds = 0
            LazyVStack {
                for row in range(40) key row {
                    HStack(spacing: 0) {
                        Rect().fill(.accent).frame(width: 40, height: 40).id("face-" + row)
                        Rect().fill(.accent).frame(width: 40, height: 40).id("mark-" + row)
                    }.id("row-" + row).onTap { taps += 1 }.onLongPress { holds += 1 }
                }
            }.frame(width: 80, height: 80)
            """)
        let hold = LoomMacPageView.scheduleLongPressWork
        defer { LoomMacPageView.scheduleLongPressWork = hold }
        for choice in ["default", "parts"] {
            var held: DispatchWorkItem?
            LoomMacPageView.scheduleLongPressWork = { held = $1 }
            let app = LoomApplicationPage(id: "parts", document: document, context: context(.light, choice), initialState: [:], frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            XCTAssertEqual(host.displayedPart(id: "face-1")?.frame, CGRect(x: 0, y: 40, width: 40, height: 40), choice)
            XCTAssertEqual(host.displayedPart(id: "face-1")?.movable, false, choice)
            XCTAssertEqual(Set(host.namedParts(in: "row-1")).intersection(["face-1", "mark-1", "mark-2"]), ["face-1", "mark-1"], choice)
            func send(_ kind: NSEvent.EventType) throws {
                let event = try XCTUnwrap(NSEvent.mouseEvent(with: kind, location: CGPoint(x: 20, y: 60), modifierFlags: [], timestamp: 1,
                                                             windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
                kind == .leftMouseDown ? host.mouseDown(with: event) : host.mouseUp(with: event)
                host.updateNow()
            }
            host.preservesPointerFocus = { $0.x < 40 }
            try send(.leftMouseDown)
            XCTAssertFalse(window.firstResponder === host, choice)
            host.cancelPress()
            held?.perform()
            try send(.leftMouseUp)
            XCTAssertEqual([app.value(of: "taps"), app.value(of: "holds")], [.int(0), .int(0)], choice)
            host.preservesPointerFocus = nil
            try send(.leftMouseDown)
            try send(.leftMouseUp)
            XCTAssertTrue(window.firstResponder === host, choice)
            XCTAssertEqual(app.value(of: "taps"), .int(1), choice)
        }
    }

    func testAHostMovesRowsOnACardPulsesAnElementAndKeepsASpokenRowOnBothPages() throws {
        let document = try LoomCompiler.compile("""
            state rows = []
            ScrollView {
                List(spacing: 0) {
                    for r in rows key r { Rect().fill(.accent).frame(width: 80, height: 20).id("r" + str(r)).label("row " + str(r)) }.rowHeight(20)
                }
            }.id("list").frame(width: 80, height: 100)
            """)
        func all(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(all) }
        var motions: [[String]] = []
        for choice in ["default", "moves"] {
            let app = LoomApplicationPage(id: "moves", document: document, context: context(.light, choice), initialState: ["rows": .list((0..<200).map(Value.int))],
                                          frame: CGRect(x: 0, y: 0, width: 80, height: 100), trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            defer { app.page?.close(); window.close() }
            (host.structuralAnimation, host.listMoveBackdrop, host.rigidListRows) = (0.4, "card", true)
            app.startSources()
            host.updateNow()
            host.pulseFocus(id: "r2", since: CACurrentMediaTime())
            XCTAssertEqual(host.attachmentLayers(id: "r2").first?.animationKeys()?.isEmpty, false, choice)
            func spoken(_ children: [Any]?) -> [String] {
                (children ?? []).compactMap { $0 as? NSAccessibilityElement }.flatMap { [$0.accessibilityLabel() ?? ""] + spoken($0.accessibilityChildren()) }
            }
            host.keepSpokenRow("r0")
            host.scrollPage(to: 1000, animated: false)
            host.updateNow()
            let read = spoken(host.accessibilityChildren())
            XCTAssertTrue(read.contains("row 0") && read.contains("row 50") && !read.contains("row 20"), choice)
            host.scrollPage(to: 0, animated: false)
            host.updateNow()
            var rows = (0..<200).map(Value.int)
            rows.insert(rows.remove(at: 40), at: 1)
            app.set(["rows": .list(rows)])
            host.updateNow()
            let root = try XCTUnwrap(host.layer)
            motions.append(all(root).flatMap { $0.animationKeys() ?? [] }.sorted())
        }
        XCTAssertEqual(Set(motions[0]), ["opacity", "transform.translation.y"])
        XCTAssertEqual(Set(motions[1]), Set(motions[0]))
    }

    func testDirectPageAnswersThemeSourcesDrawsBadgesAndReportsUpdatesWithoutAWindow() throws {
        let document = try LoomCompiler.compile("""
            import theme
            state badge = "3"
            state key = 0 from theme.key()
            state scale = 0.0 from theme.scale()
            state parts = nil from theme.components("accent")
            Text { Span(" " + badge + " ").badge("#ff0000").color(.accentText).size(11).weight("bold"); Span(" ") }.font(size: 13).frame(width: 60, height: 20).id("rating")
            """)
        for choice in ["default", "sources"] {
            var context = LoomUIContext(theme: .light, localize: { $0 })
            context.platform.directPage = choice == "default" ? nil : choice
            let app = LoomApplicationPage(id: "sources", document: document, context: context, initialState: [:], frame: CGRect(x: 0, y: 0, width: 60, height: 20), trust: .app)
            let host = try XCTUnwrap(app.platformView)
            defer { app.page?.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.startSources()
            host.updateNow()
            XCTAssertEqual(app.value(of: "key"), .int(host.theme.identity), choice)
            XCTAssertEqual(app.value(of: "scale"), host.loomBackingScale, choice)
            XCTAssertEqual(app.value(of: "parts"), host.loomColorComponents(.string("accent")), choice)
            XCTAssertNotNil(app.value(of: "parts")?.asList, choice)
            let image = try XCTUnwrap(LoomLayerSnapshot.image(of: try XCTUnwrap(host.layer), native: (1, LoomRasterSpace.sRGB)))
            let bytes = try XCTUnwrap(image.dataProvider?.data as Data?)
            let red = stride(from: 0, to: bytes.count - 3, by: 4).filter { bytes[$0] < 60 && bytes[$0 + 1] < 60 && bytes[$0 + 2] > 200 }.count
            XCTAssertGreaterThan(red, 60, choice)
            var updates = 0
            host.onUpdate = { _ in updates += 1 }
            app.set(["badge": .string("4")])
            RunLoop.main.run(until: Date().addingTimeInterval(0.1))
            XCTAssertGreaterThan(updates, 0, choice)
            guard let direct = host as? LoomMacPageView else { continue }
            direct.apply(LoomApp.Environment(), context: LoomUIContext(theme: .dark, localize: { $0 }))
            XCTAssertEqual(app.value(of: "key"), .int(LoomTheme.dark.identity))
        }
    }

    func testScrollRequestsOfTheDocumentMoveBothPages() throws {
        let document = try LoomCompiler.compile("""
            import scroll
            state rows = range(100)
            on add() { rows = range(120); scroll.to("list", "bottom", false) }
            on row(id, anchor) { scroll.to("r-" + str(id), anchor, false) }
            on offset(y) { scroll.toOffset("list", y, false) }
            on by(delta) { scroll.by("list", delta, false) }
            on reveal(id) { scroll.reveal("r-" + str(id), 5, false) }
            ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 20).fillWidth().id("r-" + str(row)) }.rowHeight(20) } }.id("list").fillWidth().fillHeight()
            """)
        var places: [[CGFloat]] = []
        for original in [true, false] {
            let app = LoomApplicationPage(id: "requests", document: document, context: context(.light, original ? nil : "requests"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
            let host = try XCTUnwrap(app.platformView)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            let asked: [(String, [LoomApp.Value])] = [("offset", [.int(300)]), ("by", [.int(40)]), ("row", [.int(50), "top"]), ("row", [.int(90), "center"]),
                                                       ("reveal", [.int(20)]), ("row", [.string("none"), "top"]), ("add", [])]
            places.append(try asked.map { name, args in
                app.handle(name, args)
                host.updateNow()
                XCTAssertFalse(host.hasPendingUpdate, name)
                return try XCTUnwrap(host.pageScroll).scrollOffset.y
            })
        }
        XCTAssertEqual(places[0], [300, 340, 1000, 1710, 395, 395, 2200])
        XCTAssertEqual(places[1], places[0])
    }

    func testBothPagesTellTheSameTabsMenusActionsAndHostedViews() throws {
        final class Box: LoomNativeControl {
            let view: NSView = NSButton(title: "Hosted", target: nil, action: nil)
            func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
        }
        let document = try LoomCompiler.compile("""
            state tab = 0
            state done = ""
            VStack(spacing: 0) {
                Segments(titles: ["One", "Two", "Three"], selected: tab).onChange { tab = newValue }.frame(width: 180, height: 30)
                HStack { Segments(titles: ["Left", "Right"], selected: 0) }.accessibility("Sides", role: "tabGroup").frame(width: 180, height: 30)
                Text("Row").frame(width: 180, height: 30).onTap { done = "tap" }.onMenu { done = "menu" }.accessibility("Row", role: "button")
                    .accessibilityAction("Archive") { done = "archive" }.accessibilityAction("Pin") { done = "pin" }
                Media("hosted").frame(width: 180, height: 30)
                Text(done).frame(width: 180, height: 30)
            }
            """)
        var told: [[String]] = []
        for original in [true, false] {
            let app = LoomApplicationPage(id: "told", document: document, context: context(.light, original ? nil : "told"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 260, height: 160), media: { _, _ in Box() }, trust: .app)
            let host = try XCTUnwrap(app.platformView)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            func all(_ parts: [Any]?) -> [any NSAccessibilityProtocol] {
                NSAccessibility.unignoredChildren(from: parts ?? []).compactMap { $0 as? any NSAccessibilityProtocol }.flatMap { [$0] + ($0 is LoomAccessibilityElement ? all($0.accessibilityChildren()) : []) }
            }
            let parts = all(host.accessibilityChildren())
            told.append(parts.map { part in
                "\(part.accessibilityRole()?.rawValue ?? "") \(part.accessibilityLabel() ?? "") \(part.accessibilityValue() ?? "") \(part.isAccessibilitySelected()) \(window.convertFromScreen(part.accessibilityFrame())) "
                    + "\((part.accessibilityCustomActions() ?? []).map(\.name)) \(part is LoomAccessibilityElement && part.isAccessibilitySelectorAllowed(#selector(NSAccessibilityProtocol.accessibilityPerformShowMenu)))"
            })
            func part(_ label: String) throws -> any NSAccessibilityProtocol { try XCTUnwrap(parts.first { $0.accessibilityLabel() == label }, label) }
            let row = try part("Row"), two = try part("Two"), frame = row.accessibilityFrame()
            XCTAssertTrue(two.accessibilityPerformPress())
            host.updateNow()
            XCTAssertEqual(app.value(of: "tab"), .int(1))
            XCTAssertEqual(row.accessibilityFrame(), frame)
            XCTAssertTrue(two.isAccessibilitySelected())
            XCTAssertTrue(row.accessibilityPerformShowMenu())
            XCTAssertEqual(app.value(of: "done"), "menu")
            XCTAssertEqual(try XCTUnwrap(row.accessibilityCustomActions()?.last).handler?(), true)
            XCTAssertEqual(app.value(of: "done"), "pin")
            XCTAssertTrue(all(host.accessibilityChildren()).contains { $0 === two })
        }
        XCTAssertTrue(told[0].contains { $0.contains("Hosted") })
        XCTAssertEqual(told[1], told[0])
    }

    func testBothPagesOfferTheTooltipsOfTheDocument() throws {
        let document = try LoomCompiler.compile("""
            state name = "one"
            state shown = true
            ScrollView { VStack(spacing: 0) {
                Rect().frame(width: 50, height: 20).tooltip(name)
                if shown { Rect().frame(width: 60, height: 20).tooltip("two") }
                Rect().frame(width: 70, height: 300).tooltip("three")
            } }.fillWidth().fillHeight()
            """)
        let rate = LoomFrameClock.benchRate, visible = LoomFrameClock.assumeVisible
        LoomFrameClock.benchRate = 60
        LoomFrameClock.assumeVisible = true
        defer { LoomFrameClock.benchRate = rate; LoomFrameClock.assumeVisible = visible }
        var told: [[LoomTooltipRegion]] = []
        for original in [true, false] {
            let app = LoomApplicationPage(id: "tips", document: document, context: context(.light, original ? nil : "tips"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 200, height: 100), trust: .app)
            let host = try XCTUnwrap(app.platformView)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            app.startSources()
            for change in [[:], ["name": "first"], ["shown": false]] as [[String: LoomApp.Value]] {
                app.set(change)
                host.updateNow()
                RunLoop.main.run(until: Date().addingTimeInterval(0.3))
                told.append((host as? LoomMacPageView)?.tooltips?.regions ?? [])
            }
            for (y, animated) in [(CGFloat(15), false), (30, true)] {
                host.scrollPage(to: y, animated: animated)
                host.updateNow()
                RunLoop.main.run(until: Date().addingTimeInterval(animated ? 1 : 0.3))
                told.append((host as? LoomMacPageView)?.tooltips?.regions ?? [])
                XCTAssertEqual(host.pageScroll?.scrollOffset.y, y)
            }
        }
        XCTAssertEqual(told[1].map(\.text), ["first", "two", "three"])
        XCTAssertEqual(told[2].map(\.text), ["first", "three"])
        XCTAssertEqual(Array(told[5..<8]), Array(told[..<3]))
        XCTAssertEqual(told[8].map(\.rect.height), [5, 95])
        XCTAssertEqual(told[9].map(\.rect.height), [100])
    }

    func testDirectPageRaisesTheSwitchLensAndFollowsTheWindowState() throws {
        let enabled = LoomControlLens.enabled
        LoomControlLens.enabled = { true }
        defer { LoomControlLens.enabled = enabled }
        let document = try LoomCompiler.compile("""
            state on = false
            VStack(spacing: 0) {
                Toggle(value: on).onTap { on = !on }.id("switch")
                ZStack {}.frame(width: 100, height: 40).backdrop(material: "light", followsWindow: true)
            }
            """)
        for choice in ["default", "window"] {
            var context = LoomUIContext(theme: .light, localize: { $0 })
            context.platform.directPage = choice == "default" ? nil : choice
            let app = LoomApplicationPage(id: "window", document: document, context: context, initialState: [:], frame: CGRect(x: 0, y: 0, width: 100, height: 80), trust: .app)
            let host = try XCTUnwrap(app.platformView), direct = host as? LoomMacPageView
            XCTAssertNotNil(direct)
            let renderer = try XCTUnwrap(direct?.renderer)
            let window = NSWindow(contentRect: host.frame, styleMask: .titled, backing: .buffered, defer: true)
            window.isReleasedWhenClosed = false
            window.contentView = host
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            XCTAssertTrue(renderer.windowInactive, choice)
            XCTAssertTrue(renderer.dustFrozen, choice)
            for name in [NSWindow.didBecomeKeyNotification, NSWindow.didResignMainNotification] {
                renderer.setWindowInactive(false)
                NotificationCenter.default.post(name: name, object: window)
                XCTAssertTrue(renderer.windowInactive, "\(choice) \(name.rawValue)")
            }
            guard let direct, LoomLensLayers.available else { continue }
            let place = try XCTUnwrap(host.pageRect(id: "switch", skipHidden: true))
            func press(_ type: NSEvent.EventType) throws -> NSEvent {
                try XCTUnwrap(NSEvent.mouseEvent(with: type, location: host.convert(CGPoint(x: place.midX, y: place.midY), to: nil), modifierFlags: [], timestamp: 1,
                                                 windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
            }
            func lenses(_ count: Int) {
                let deadline = Date().addingTimeInterval(2)
                repeat { RunLoop.main.run(until: Date().addingTimeInterval(0.02)); host.needsLayout = true; host.updateNow() } while direct.thumbLenses.mounted.count != count && Date() < deadline
                XCTAssertEqual(direct.thumbLenses.mounted.count, count)
            }
            XCTAssertEqual(direct.thumbLenses.mounted.count, 0)
            host.mouseDown(with: try press(.leftMouseDown))
            lenses(1)
            host.mouseUp(with: try press(.leftMouseUp))
            lenses(0)
        }
    }

    func testBothPagesAnswerSwipeAndHitQueries() throws {
        let document = try LoomCompiler.compile("""
            state page = 1
            VStack(spacing: 0) {
                Pager(selection: $page) { Rect().fill(.accent) Rect().fill(.separator) }.frame(width: 100, height: 40)
                ScrollView(.horizontal) { Rect().fill(.accent).frame(width: 300, height: 40) }.frame(width: 100, height: 40)
                Rect().fill(.accent).frame(width: 100, height: 40).id("tile").onDrag { page = 1 }
            }
            """)
        var answers: [[String]] = []
        for choice in ["default", "swipes"] {
            var context = LoomUIContext(theme: .light, localize: { $0 })
            context.platform.directPage = choice == "default" ? nil : choice
            let app = LoomApplicationPage(id: "swipes", document: document, context: context, initialState: [:], frame: CGRect(x: 0, y: 0, width: 100, height: 120), trust: .app)
            let host = try XCTUnwrap(app.platformView)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            var answer = ["\(host.pagerBlocksSwipeBack)"]
            for y in [20.0, 60, 100] {
                let point = CGPoint(x: 50, y: y)
                answer.append("\(host.ownsHorizontalSwipe(atWindowPoint: host.convert(point, to: nil)) { _ in 0 }) \(host.hitsHorizontalScroll(at: point)) \(host.hitsDrag(at: point)) \(host.hitID(at: point) { !$0.isEmpty } ?? "-")")
            }
            app.set(["page": .int(0)])
            host.updateNow()
            answer.append("\(host.pagerBlocksSwipeBack)")
            answers.append(answer)
        }
        XCTAssertEqual(answers[0], answers[1])
        XCTAssertEqual([answers[0].first, answers[0].last], ["true", "false"])
        XCTAssertTrue(answers[0][3].hasSuffix("true tile"))
    }

    func testRowsFollowAChangedSpaceAtOnceAndASwipedRowComesToRestWithoutAnotherEvent() throws {
        let document = try LoomCompiler.compile("""
            state space = 90
            ScrollView {
                List(spacing: 0) {
                    Rect().frame(height: space).fillWidth()
                    for r in range(0, 20) key r {
                        Rect().fill(.accent).frame(height: 40).fillWidth().id("r" + str(r)).reveal(trailing: [["id": "pin", "title": "Pin"]]) { }
                    }
                }
            }.id("rows").frame(width: 300, height: 200)
            """)
        for choice in ["default", "rest"] {
            let app = LoomApplicationPage(id: "rest", document: document, context: context(.light, choice), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 300, height: 200), trust: .app)
            let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            defer { app.page?.close(); window.close() }
            host.structuralAnimation = 0.4
            app.startSources()
            host.updateNow()
            app.set(["space": .int(40)])
            host.updateRows(in: "rows", holding: nil, keepingOffset: true, animated: false)
            XCTAssertEqual(host.pageRect(id: "r0")?.minY, 40, choice)
            XCTAssertEqual(host.structuralAnimation, 0.4)
            var changes: [String?] = []
            host.onRevealChange = { changes.append($0) }
            let place = host.convert(CGPoint(x: 150, y: 60), to: nil)
            for (index, phase) in [1, 2, 2, 2, 4].enumerated() {
                let event = try XCTUnwrap(wheel(dx: index == 4 ? 0 : -30, phase: Int64(phase)).cgEvent)
                event.location = CGPoint(x: place.x, y: CGDisplayBounds(CGMainDisplayID()).height - place.y)
                event.setIntegerValueField(try XCTUnwrap(CGEventField(rawValue: 137)), value: 1)
                host.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: event)))
                host.updateNow()
            }
            XCTAssertTrue(host.isRevealActive, choice)
            XCTAssertEqual(changes.count, 1, choice)
            host.closeReveal(animated: true)
            let end = Date().addingTimeInterval(3)
            while host.isRevealActive, Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
            XCTAssertFalse(host.isRevealActive, choice)
            XCTAssertEqual(changes.count, 2, choice)
            XCTAssertEqual(changes.last, .some(nil), choice)
        }
    }

    func testApplicationPageMountsDecodedImage() throws {
        let doc = try LoomCompiler.compile("""
            state key = 1
            on show() { emit("seen", key) }
            Image("avatar").frame(width: 30, height: 30)
            """)
        let images = LoomSnapshotImages()
        let image = try XCTUnwrap(LoomBitmap.image([0, 0, 255, 255], width: 1, height: 1, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB()))
        images.set(image, for: "avatar")
        let app = LoomApplicationPage(id: "photos", document: doc, context: context(.light, "photos"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 90, height: 90), images: images, trust: .app)
        XCTAssertTrue(app.platformView is LoomMacPageView)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        var ready = 0, seen: [LoomApp.Value] = []
        app.onReady = { ready += 1 }
        app.onFailure = { XCTFail(String(describing: $0)) }
        app.onEvent = { _, args in seen += args }
        app.startSources()
        host.updateNow()
        XCTAssertTrue(shows(image, in: try XCTUnwrap(host.layer)))
        drain()
        XCTAssertEqual(ready, 1)
        app.set(["key": .int(23)])
        XCTAssertTrue(app.handle("show"))
        XCTAssertEqual(seen, [.int(23)])
        app.page?.close()
    }

    func testPageMountUsesTheWholeCompiledDocumentRegardlessOfItsName() throws {
        let plain = try LoomCompiler.compile(#"VStack { Text("Hello") Button("Done") {} }"#)
        let frame = CGRect(x: 0, y: 0, width: 260, height: 120)
        var context = self.context(.light, nil)
        func check(_ document: Document, _ direct: Bool, acceptsMount: Bool = true) {
            let app = LoomApplicationPage(id: "sample", document: document, context: context, initialState: [:], frame: frame, trust: .app, mountsPlatformView: acceptsMount)
            XCTAssertEqual(app.platformView is LoomMacPageView, direct)
            XCTAssertEqual(app.platformView == nil, !direct)
            app.page?.close()
        }
        check(plain, true)
        check(plain, false, acceptsMount: false)
        check(try LoomCompiler.compile("meta sections = \"pages\"\nText(\"Title\")"), true)
        check(try LoomCompiler.compile("state hidden = false\nVStack { if hidden { TextField(\"Pin\").secure(hidden) } }"), true)
        check(try LoomCompiler.compile(#"TextField("Credential").contentType("password")"#), true)
        check(try LoomCompiler.compile(#"TextField("Public").secure(false)"#), true)
        check(try LoomCompiler.compile(#"Button("Close") {}.glass(radius: 18)"#), true)
        check(try LoomCompiler.compile(#"HStack { Text("Rank") }.glass(radius: 10, look: "baked")"#), true)
        check(try LoomCompiler.compile("meta host = \"Test.Host\"\nmeta containerBackground = \"card\"\nText(\"Title\")"), true)
        context.platform.directPage = "off"
        check(plain, false)
    }

    func testDirectSceneAndPhysicsReceiveGameKeysOnce() throws {
        for scene in [#"Scene3D(shadows: false) { Mesh(.box) }"#, #"""
        Physics(gravity: [0, 0]) {
            Sprite("hero", clip: "idle").frame(width: 20, height: 20).body(.platformer)
        }
        """#] {
            let assets = scene.hasPrefix("Physics") ? #"""
            import p2d
            pixels art(palette: ["a": "#ff0000"], size: [2, 2], data: "aa\naa")
            spritesheet hero(image: "art", frame: 2, clips: ["idle": ["frames": [0]]])
            """# : ""
            let document = try LoomCompiler.compile("""
            \(assets)
            state presses = []
            on key(name, down) { presses = presses + [[name, down]] }
            \(scene).frame(width: 120, height: 100)
            """)
            let app = LoomApplicationPage(id: "world", document: document, context: .init(theme: .light, localize: { $0 }),
                initialState: [:], frame: CGRect(x: 0, y: 0, width: 120, height: 100), trust: .app)
            defer { app.page?.close() }
            app.onFailure = { XCTFail(String(describing: $0)) }
            let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
            app.startSources()
            host.updateNow()
            for type in [NSEvent.EventType.keyDown, .keyUp] {
                let event = try XCTUnwrap(NSEvent.keyEvent(with: type, location: .zero, modifierFlags: [], timestamp: 0,
                    windowNumber: 0, context: nil, characters: "w", charactersIgnoringModifiers: "w", isARepeat: false, keyCode: 13))
                if type == .keyDown { host.keyDown(with: event) } else { host.keyUp(with: event) }
            }
            XCTAssertEqual(host.session.value(of: "presses"), .list([.list(["w", true]), .list(["w", false])]))
        }
    }

    func testDirectImageParticlesUseTheExistingEmitter() throws {
        let document = try LoomCompiler.compile("""
        state shown = true
        if shown {
            Particles(image: "star", birthRate: 20, lifetime: 1.5).frame(width: 82, height: 36)
        }
        """)
        var theme = LoomTheme.light
        let image = FakeImageSource.image("star")
        theme.images = { $0 == "star" ? image : nil }
        let app = LoomApplicationPage(id: "sparks", document: document, context: .init(theme: theme, localize: { $0 }),
            initialState: [:], frame: CGRect(x: 0, y: 0, width: 180, height: 80), trust: .app)
        defer { app.page?.close() }
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        app.onFailure = { XCTFail(String(describing: $0)) }
        app.startSources()
        host.updateNow()
        func sparks(_ layer: CALayer) -> CAEmitterLayer? {
            (layer as? CAEmitterLayer) ?? layer.sublayers?.lazy.compactMap(sparks).first
        }
        let root = try XCTUnwrap(host.layer)
        let emitter = try XCTUnwrap(sparks(root))
        XCTAssertEqual(emitter.bounds.size, CGSize(width: 82, height: 36))
        let cell = try XCTUnwrap(emitter.emitterCells?.first)
        XCTAssertTrue(cell.contents as AnyObject? === image)
        XCTAssertEqual(cell.birthRate, 20)
        app.set(["shown": false])
        host.updateNow()
        XCTAssertNil(sparks(root))
    }

    func testAProgressRingShowsTheThemedPictureOfItsHost() throws {
        let document = try LoomCompiler.compile(#"RadialProgress("icon", progress: 0, image: "star").background(.accent).color(.white).frame(width: 40, height: 40)"#)
        let image = FakeImageSource.image("star")
        let pictures = try ["ring", nil].map { direct in
            var theme = LoomTheme.light
            theme.images = { $0 == "star" ? image : nil }
            let app = LoomApplicationPage(id: "ring", document: document, context: context(theme, direct), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 60, height: 60), trust: .app)
            defer { app.page?.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.startSources()
            return try pixels(app)
        }
        XCTAssertEqual(pictures[0], pictures[1])
    }

    func testDirectGlassMatchesTheOriginalSurfaceAndReleasesItsHost() throws {
        let document = try LoomCompiler.compile("""
        state shown = true
        ZStack {
            if shown {
                HStack {
                    Text("Label").frame(width: 84, height: 32).glass(radius: 14, tint: .accent, interactive: true)
                    Rect().frame(width: 68, height: 32).glass(radius: 16, look: "baked")
                }.glassGroup(spacing: 4)
            }
        }.fillWidth().fillHeight()
        """)
        let frame = CGRect(x: 0, y: 0, width: 220, height: 64)
        try assertBothPagesDrawAlike("glass", document, frame)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        let pane = try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()")
        let child = openPage(document: pane)
        context.makeGlass = { _ in LoomHostedControl(child) }
        context.platform.directPage = nil
        let app = LoomApplicationPage(id: "glass", document: document, context: context, initialState: [:], frame: frame, trust: .app)
        defer { app.page?.close() }
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        autoreleasepool {
            app.startSources()
            host.updateNow()
            XCTAssertTrue(child.isDescendant(of: host))
            app.set(["shown": false])
            host.updateNow()
        }
        drain()
        XCTAssertFalse(child.isDescendant(of: host))
    }

    func testDirectPagePressesAndReleasesTheGlassThatNamesTheControl() throws {
        guard #available(macOS 26, *) else { throw XCTSkip("needs Liquid Glass") }
        let document = try LoomCompiler.compile("""
        state presses = 0
        ZStack(alignment: .topLeading) {
            HStack(spacing: 20) {
                ZStack {}.frame(width: 40, height: 40).glass(radius: 20, pressedBy: ["voice"], carries: ["icon"])
                ZStack {}.frame(width: 40, height: 40).glass(radius: 20)
            }.glassGroup(spacing: 8)
            ZStack { Rect().fill(.accent).frame(width: 20, height: 20).id("icon") }.frame(width: 40, height: 40).onTap { presses += 1 }.id("voice")
        }.fillWidth().fillHeight()
        """)
        var context = context(.light, nil)
        context.makeGlass = { _ in LoomHostedControl(NSGlassEffectView()) }
        context.makeGlassGroup = { spacing in
            let group = NSGlassEffectContainerView()
            (group.wantsLayer, group.spacing, group.contentView) = (true, spacing, LoomGlassHostView(frame: .zero))
            return LoomHostedControl(group)
        }
        let app = LoomApplicationPage(id: "press", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.updateNow()
        let place = host.convert(try XCTUnwrap(host.pageRect(id: "voice")), to: nil)
        func send(_ type: NSEvent.EventType, _ shift: CGFloat, _ take: (NSEvent) -> Void) throws -> [CATransform3D?] {
            take(try XCTUnwrap(NSEvent.mouseEvent(with: type, location: CGPoint(x: place.midX + shift, y: place.midY), modifierFlags: [], timestamp: 1,
                                                  windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)))
            host.updateNow()
            return host.renderer.liveGlassGroups.values.flatMap(\.tiers).flatMap(\.members).sorted { $0.placed.minX < $1.placed.minX }.map(\.pressTransform)
        }
        let lifted = try send(.leftMouseDown, 0, host.mouseDown)
        XCTAssertEqual(lifted.count, 2)
        XCTAssertEqual(try XCTUnwrap(lifted.first ?? nil).m11, 1.1, accuracy: 1e-6)
        XCTAssertNil(try XCTUnwrap(lifted.last))
        let pulled = try XCTUnwrap(try send(.leftMouseDragged, 12, host.mouseDragged).first ?? nil)
        XCTAssertGreaterThan(pulled.m11, pulled.m22)
        XCTAssertGreaterThan(pulled.m41, 0)
        XCTAssertEqual(try send(.leftMouseUp, 0, host.mouseUp).compactMap { $0 }.count, 0)
        XCTAssertEqual(try send(.leftMouseDown, 0, host.mouseDown).compactMap { $0 }.count, 1)
        XCTAssertEqual(try send(.leftMouseUp, 0, host.mouseUp).compactMap { $0 }.count, 0)
        XCTAssertEqual(app.value(of: "presses"), .int(1))
    }

    func testGlassOfAGroupFollowsItsPaneThroughTheFramesOfAMoveOnADirectPage() throws {
        guard #available(macOS 26, *) else { throw XCTSkip("needs Liquid Glass") }
        let document = try LoomCompiler.compile("""
        state wide = false
        ZStack(alignment: .topLeading) {
            ZStack {}.frame(width: wide ? 160 : 100, height: 40).glass(radius: 20).animation(duration: 0.2, curve: "easeOut").id("pane")
        }.frame(width: 200, height: 80).glassGroup(spacing: 8)
        """)
        var context = context(.light, nil)
        context.makeGlass = { _ in LoomHostedControl(NSGlassEffectView()) }
        context.makeGlassGroup = { spacing in
            let group = NSGlassEffectContainerView()
            (group.wantsLayer, group.spacing, group.contentView) = (true, spacing, LoomGlassHostView(frame: .zero))
            return LoomHostedControl(group)
        }
        let app = LoomApplicationPage(id: "move", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.updateNow()
        func width() throws -> CGFloat { try XCTUnwrap(host.renderer.liveGlassGroups.values.flatMap(\.tiers).flatMap(\.members).first).placed.width }
        XCTAssertEqual(try width(), 100)
        app.set(["wide": true])
        host.updateNow()
        let start = Date().timeIntervalSince1970
        _ = host.display.advance(to: start + 0.06)
        XCTAssertGreaterThan(try width(), 101)
        XCTAssertLessThan(try width(), 160)
        _ = host.display.advance(to: start + 1)
        XCTAssertEqual(try width(), 160)
    }

    func testGlassOfAGroupGetsTheRoomOfItsGroupWhenADirectPageGrows() throws {
        guard #available(macOS 26, *) else { throw XCTSkip("needs Liquid Glass") }
        let document = try LoomCompiler.compile("""
        ZStack(alignment: .topLeading) {
            ZStack {}.fillWidth().frame(height: 40).glass(radius: 20).id("pane")
        }.fillWidth().fillHeight().glassGroup(spacing: 8)
        """)
        var context = context(.light, nil)
        context.makeGlass = { _ in LoomHostedControl(NSGlassEffectView()) }
        context.makeGlassGroup = { spacing in
            let group = NSGlassEffectContainerView()
            (group.wantsLayer, group.spacing, group.contentView) = (true, spacing, LoomGlassHostView(frame: .zero))
            return LoomHostedControl(group)
        }
        let app = LoomApplicationPage(id: "grow", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.updateNow()
        let tier = try XCTUnwrap(host.renderer.liveGlassGroups.values.flatMap(\.tiers).first)
        XCTAssertEqual(tier.size, CGSize(width: 200, height: 80))
        for size in [CGSize(width: 300, height: 90), CGSize(width: 340, height: 90), CGSize(width: 260, height: 70)] {
            host.frame.size = size
            host.updateNow()
            XCTAssertEqual(tier.members.first?.placed.width, size.width)
            XCTAssertEqual(tier.size, size)
        }
    }

    func testDirectPagePressesDrawnGlassOfAGroupWhereTheSystemHasNone() throws {
        let document = try LoomCompiler.compile("""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                ZStack {}.frame(width: 40, height: 40).glass(radius: 20, pressedBy: ["voice"]).id("pane")
            }.frame(width: 200, height: 80).glassGroup(spacing: 8)
            ZStack { Text("A") }.frame(width: 40, height: 40).onTap { }.id("voice")
        }.fillWidth().fillHeight()
        """)
        let app = LoomApplicationPage(id: "drawn", document: document, context: context(.light, nil), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.updateNow()
        let place = host.convert(try XCTUnwrap(host.pageRect(id: "voice")), to: nil)
        func width(_ type: NSEvent.EventType, _ take: (NSEvent) -> Void) throws -> CGFloat {
            take(try XCTUnwrap(NSEvent.mouseEvent(with: type, location: CGPoint(x: place.midX, y: place.midY), modifierFlags: [], timestamp: 1,
                                                  windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)))
            host.updateNow()
            return try XCTUnwrap(host.attachmentLayers(id: "pane").lazy.compactMap(\.rustGlassLayer).first).frame.width
        }
        XCTAssertEqual(try width(.leftMouseDown, host.mouseDown), 44, accuracy: 1e-6)
        XCTAssertEqual(try width(.leftMouseUp, host.mouseUp), 40, accuracy: 1e-6)
    }

    func testDirectRowsKeepTheFirstVisibleKeyWhenPagesChangeAboveAndBelow() throws {
        let document = try LoomCompiler.compile("""
        state sections = ["rest": []]
        ScrollView {
            List(spacing: 0) {
                for row in sections.rest key row.id { Rect().frame(height: 40).fillWidth().id(row.id) }.rowHeight(40)
            }
        }.id("rows").fillHeight().fillWidth()
        """)
        let app = LoomApplicationPage(id: "list", document: document, context: context(.light, nil), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 260, height: 160), trust: .app)
        app.startSources()
        let page = try XCTUnwrap(app.page)
        defer { page.close() }
        let view = try XCTUnwrap(app.platformView as? LoomMacPageView)
        func row(_ index: Int) -> Row { Row(key: "r\(index)", value: ["id": .string("r\(index)")]) }
        try page.replaceRows("sections.rest", after: nil, removing: [], inserting: (0..<20).map(row))
        view.updateRows(in: "rows", holding: nil, keepingOffset: false, animated: false)
        var moved: CGFloat?
        view.onUpdate = { [weak view] _ in moved = view?.rowViewport(in: "")?.offset }
        view.scrollRows(in: "rows", to: 173, animated: false)
        XCTAssertEqual(moved, 173)
        let layout = try XCTUnwrap(view.rowLayout(in: "rows"))
        XCTAssertEqual(layout.rowOffsets, (0..<20).map { CGFloat($0 * 40) })
        XCTAssertEqual(layout.rowHeightList, Array(repeating: 40, count: 20))
        XCTAssertEqual(layout.originY, 0)
        XCTAssertEqual(layout.index(of: .string("r7")), 7)
        XCTAssertNil(view.rowLayout(in: "missing"))
        let first = try XCTUnwrap(view.visibleRows(within: "rows").first)
        XCTAssertEqual(first.key, .string("r4"))
        XCTAssertEqual(first.rect.minY, -13, accuracy: 0.01)
        let held = try XCTUnwrap(view.rowPosition(in: "rows"))
        XCTAssertEqual(held, .init(key: first.key, offset: first.rect.minY))
        try page.replaceRows("sections.rest", after: nil, removing: [], inserting: [row(-1)])
        view.updateRows(in: "rows", holding: held, keepingOffset: false, animated: false)
        XCTAssertEqual(view.rowViewport(in: "rows")?.offset, 213)
        try page.replaceRows("sections.rest", after: "r19", removing: [], inserting: [row(20)])
        view.updateRows(in: "rows", holding: nil, keepingOffset: true, animated: false)
        XCTAssertEqual(view.visibleRows(within: "rows").first?.rect, first.rect)
        XCTAssertEqual(view.renderedRow(at: CGPoint(x: 10, y: 4), within: "rows")?.key, first.key)
        view.scrollRows(in: "rows", to: 0, animated: false)
        try page.replaceRows("sections.rest", after: nil, removing: [], inserting: [row(-2)])
        view.updateRows(in: "rows", holding: nil, keepingOffset: true, animated: false)
        XCTAssertEqual(view.visibleRows(within: "rows").first?.key, .string("r-2"))
    }

    func testDirectPageHidesSecretAndProtectedGroupsWithoutAShield() throws {
        let document = try LoomCompiler.compile("""
            VStack {
                TextField("Password").secretField("pin").frame(width: 200, height: 30)
                Text("Private").preventsCapture()
                Text("Public")
            }
            """)
        let context = self.context(.light, "protected")
        let app = LoomApplicationPage(id: "protected", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 260, height: 120), trust: .app)
        XCTAssertTrue(app.platformView is LoomMacPageView)
        app.page?.close()
        var mounted: LoomMacPageView?
        let destination = Destination { page, _, values, _ in
            let host = LoomMacPageView(page: page, document: document, context: context, values: values,
                                       frame: CGRect(x: 0, y: 0, width: 260, height: 120), images: nil)
            try page.attach(host.session)
            mounted = host
        }
        let page = try LoomApp.open(document: "protected", in: destination, values: [:], environment: .init(), events: self)
        defer { page.close() }
        let host = try XCTUnwrap(mounted)
        host.display.protectLayer = nil
        host.apply(.init(), context: nil)
        host.layoutSubtreeIfNeeded()
        func guarded(_ layer: CALayer) -> Int {
            if NSStringFromClass(type(of: layer)).hasSuffix("LoomProtectedLayer") {
                XCTAssertTrue(layer.isHidden)
                return 1
            }
            return layer.sublayers?.reduce(0) { $0 + guarded($1) } ?? 0
        }
        XCTAssertEqual(guarded(try XCTUnwrap(host.layer)), 2)
    }

    func testDirectTextMovingFromSRGBToP3AtTheSameScaleMatchesAFreshP3Window() throws {
        let document = try LoomCompiler.compile(##"Text("Colour").foreground("#FF7700").font(size: 22)"##)
        let rect = CGRect(x: 0, y: 0, width: 180, height: 50)
        func pixels(start: NSColorSpace) throws -> Data {
            let window = NSWindow(contentRect: rect, styleMask: .borderless, backing: .buffered, defer: true)
            window.isReleasedWhenClosed = false
            window.colorSpace = start
            let app = LoomApplicationPage(id: "colour", document: document, context: context(.light, "colour"), initialState: [:], frame: rect, trust: .app)
            let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
            window.contentView = host
            defer { app.page?.close(); window.close() }
            app.startSources()
            let scale = window.backingScaleFactor
            func text() throws -> Data {
                host.layoutSubtreeIfNeeded()
                var layers = [try XCTUnwrap(host.layer)]
                while let layer = layers.popLast() {
                    if let label = layer as? CATextLayer, label.string as? String == "Colour" {
                        let space = LoomRasterSpace.of(host.window)
                        let image = try XCTUnwrap(LoomLayerSnapshot.image(of: label, native: (scale, space)))
                        let bytes = try XCTUnwrap(image.dataProvider?.data as Data?)
                        XCTAssertTrue(bytes.contains { $0 != 0 })
                        return bytes
                    }
                    layers += layer.sublayers ?? []
                }
                return try XCTUnwrap(nil as Data?, "No native text layer")
            }
            let initial = try text()
            if start == .displayP3 { return initial }
            window.colorSpace = .displayP3
            host.viewDidChangeBackingProperties()
            XCTAssertEqual(window.backingScaleFactor, scale)
            let moved = try text()
            XCTAssertNotEqual(initial, moved)
            return moved
        }
        XCTAssertEqual(try pixels(start: .sRGB), try pixels(start: .displayP3))
    }

    func testDirectPageTilesTheThemePattern() throws {
        let document = try LoomCompiler.compile(#"Rect().gradient(type: "wallpaper", phase: 0).fillWidth().fillHeight()"#)
        let pattern = try XCTUnwrap(LoomBitmap.image([0, 0, 255, 255], width: 1, height: 1, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB()))
        var context = self.context(.light, "pattern")
        context.theme.wallpaper = .pattern(pattern, size: CGSize(width: 32, height: 32), colors: [.white], intensity: 50, rotation: 0)
        let app = LoomApplicationPage(id: "pattern", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 240, height: 100), trust: .app)
        app.startSources()
        var layers = [try XCTUnwrap(app.platformView.layer)]
        while let layer = layers.popLast() {
            if layer.contents as AnyObject? === pattern { return }
            layers += layer.sublayers ?? []
        }
        XCTFail("Missing theme pattern")
    }

    func testBothPagesLeaveTheAccessibilityTreeWhenTheAppSwitchesItOff() throws {
        let document = try LoomCompiler.compile("Text(\"One\")"), frame = CGRect(x: 0, y: 0, width: 60, height: 30)
        defer { LoomPlatformView.accessibilityTreeEnabled = { true } }
        for direct in [false, true] {
            let app = LoomApplicationPage(id: "parent", document: document, context: context(.light, direct ? "parent" : nil), initialState: [:], frame: frame, trust: .app)
            let host: NSView = try XCTUnwrap(app.platformView), window = self.window(frame, host)
            defer { app.page?.close(); window.close() }
            LoomPlatformView.accessibilityTreeEnabled = { true }
            XCTAssertNotNil(host.accessibilityParent())
            LoomPlatformView.accessibilityTreeEnabled = { false }
            XCTAssertNil(host.accessibilityParent())
        }
    }

    func testDirectPageShowsAPatternOfThePictureSourceUnderAHostViewThatLiesUnderThePage() throws {
        let document = try LoomCompiler.compile(#"""
            ZStack(alignment: .topLeading) {
                Rect().gradient(colors: ["#ffffff"], type: "wallpaper", phase: 0, pattern: "photo:pattern", patternSize: [32, 32], intensity: 50).fillWidth().fillHeight().belowNatives()
                Text("over").margin(leading: 10, top: 10)
                Media("sunk").frame(width: 200, height: 80)
            }.fillWidth().fillHeight()
            """#)
        let images = FakeImageSource()
        (images.synchronous, images.prefix) = (false, "photo:")
        let sunk = PageSlot()
        sunk.view.wantsLayer = true
        let child = try XCTUnwrap(sunk.view.layer)
        child.zPosition = -1
        let app = LoomApplicationPage(id: "sunk", document: document, context: context(.light, "sunk"), initialState: [:], frame: CGRect(x: 0, y: 0, width: 240, height: 100),
                                      images: images, media: { _, _ in sunk }, trust: .app)
        app.startSources()
        let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        host.updateNow()
        XCTAssertTrue(app.platformView is LoomMacPageView)
        XCTAssertEqual(child.zPosition, -1)
        let pattern = try XCTUnwrap(LoomBitmap.image([0, 0, 255, 255], width: 1, height: 1, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB()))
        func holder() -> CALayer? {
            var layers = host.layer?.sublayers ?? []
            while let layer = layers.popLast() {
                if layer.contents as AnyObject? === pattern { return layer }
                layers += layer.sublayers ?? []
            }
            return nil
        }
        XCTAssertNil(holder())
        try XCTUnwrap(images.loads.last).update(pattern, false)
        host.updateNow()
        let paper = try XCTUnwrap(holder())
        let root = try XCTUnwrap(sequence(first: paper, next: \.superlayer).first { $0.superlayer === host.layer })
        XCTAssertLessThan(root.zPosition, child.zPosition)
    }

    func testStyledLabelMatchesTheOriginalPageInBothThemes() throws {
        let doc = try LoomCompiler.compile("""
            VStack {
                Text("Title").fontWeight(.semibold).textAlign(.center).frame(width: 210, height: 32)
                Text("Two lines of text in a narrow frame").lineLimit(2).frame(width: 140)
                Text("A **marked** word").markdown().selectable()
            }
            """)
        try assertBothPagesDrawAlike("labels", doc, CGRect(x: 0, y: 0, width: 240, height: 140))
    }

    func testContentThatArrivesInAnOpenPageComesToRestWhereAFreshPagePutsIt() throws {
        let document = try LoomCompiler.compile("""
            state loaded = false
            state ready = false
            ScrollView {
                VStack(spacing: 0, alignment: .leading) {
                    if ready {
                        for row in range(12) key row {
                            HStack(spacing: 0) {
                                Rect().fill(.accent).frame(width: 30, height: 20)
                                Spacer()
                                ZStack(alignment: .trailing) {
                                    HStack(spacing: 0) {
                                        if loaded { Rect().fill(.accent).frame(width: 9, height: 13).padding(leading: 16, top: 3, bottom: 3) }
                                        else { Rect().fill(.accent).frame(width: 32, height: 13).margin(leading: 16) }
                                        Rect().fill(.accent).frame(width: 8, height: 12).padding(leading: 6)
                                    }.opacity(1).keyframes(opacity: [], times: [0, 0.625, 1], duration: 0.4)
                                }
                            }.frame(height: 40).fillWidth()
                        }
                    }
                    Rect().fill(.accent).frame(width: 50, height: 20)
                }.fillWidth()
            }.background(.background).fillWidth().fillHeight()
            """)
        let frame = CGRect(x: 0, y: 0, width: 200, height: 220), rate = LoomFrameClock.benchRate, visible = LoomFrameClock.assumeVisible
        LoomFrameClock.benchRate = 60
        LoomFrameClock.assumeVisible = true
        defer { LoomFrameClock.benchRate = rate; LoomFrameClock.assumeVisible = visible }
        func rest(_ steps: [[String: LoomApp.Value]], from state: [String: LoomApp.Value]) throws -> (first: Data, last: Data) {
            let app = LoomApplicationPage(id: "late", document: document, context: context(.light, "late"), initialState: state, frame: frame, trust: .app)
            let host = try XCTUnwrap(app.platformView), window = window(frame, NSView(frame: frame))
            defer { app.page?.close(); window.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            host.structuralAnimation = 0.2
            window.contentView?.addSubview(host)
            app.startSources()
            host.updateNow()
            host.setScrollInsets(top: 50, bottom: 20)
            for step in steps { app.set(step); host.updateNow() }
            let first = try pixels(app)
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.5))
            return (first, try pixels(app))
        }
        let ready: [String: LoomApp.Value] = ["ready": .bool(true)], loaded: [String: LoomApp.Value] = ["loaded": .bool(true)]
        let fresh = try rest([], from: ready.merging(loaded) { $1 }).last
        let late = try rest([ready, loaded], from: [:])
        XCTAssertFalse(late.first == fresh)
        XCTAssertTrue(late.last == fresh)
    }

    func testDirectPageUsesTheStyledLettersOfMarkdownAndSpans() throws {
        let document = try LoomCompiler.compile("""
            VStack {
                Text("**Open** [the guide](guide)").markdown()
                Text(spans: [["text": "Prefix "], ["text": "Link", "link": "target"]])
            }
            """)
        var pictures: [Data] = []
        for choice in ["default", "links"] {
            let app = LoomApplicationPage(id: "links", document: document, context: context(.light, choice), initialState: [:], frame: CGRect(x: 0, y: 0, width: 240, height: 100), trust: .app)
            let host = try XCTUnwrap(app.platformView)
            defer { app.page?.close() }
            app.startSources()
            host.updateNow()
            let image = NSBitmapImageRep(cgImage: try XCTUnwrap(LoomLayerSnapshot.image(of: try XCTUnwrap(host.layer), native: (2, LoomRasterSpace.sRGB))))
            var inks: [Int] = []
            for lines in [0..<(image.pixelsHigh / 2), (image.pixelsHigh / 2)..<image.pixelsHigh] {
                let colors = lines.flatMap { y in (0..<image.pixelsWide).compactMap { image.colorAt(x: $0, y: y) } }
                inks += [colors.filter { $0.brightnessComponent < 0.3 }.count, colors.filter { $0.blueComponent - $0.redComponent > 0.5 }.count]
            }
            for ink in inks { XCTAssertGreaterThan(ink, 10, "\(choice) \(inks)") }
            XCTAssertEqual(host.accessibilityChildren()?.compactMap { ($0 as? LoomAccessibilityElement)?.accessibilityLabel() }.filter { $0.contains(" ") }.sorted(), ["Open the guide", "Prefix Link"])
            pictures.append(try XCTUnwrap(image.tiffRepresentation))
        }
        XCTAssertEqual(pictures[0], pictures[1])
    }

    func testDirectPageUsesTheDocumentBackgroundAndTheCurrentRowFont() throws {
        let document = try LoomCompiler.compile("""
            meta background = "surface"
            VStack {
                Text("Row").font(.row)
                Text("Sized").font(size: 12)
            }
            """)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.theme.fontSizes["row"] = (14, "regular")
        context.platform.directPage = "list"
        let app = LoomApplicationPage(id: "list", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 300, height: 220), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        defer { app.page?.close() }
        app.startSources()
        for size in [CGFloat(14), 17] {
            if size == 17 {
                context.theme = .dark
                context.theme.fontSizes["row"] = (size, "medium")
                app.update(context: context, themeOnly: true)
            }
            host.layoutSubtreeIfNeeded()
            var layers = [try XCTUnwrap(host.layer)]
            var fonts = [String: CGFloat]()
            let surface = try XCTUnwrap(context.theme.colors["surface"])
            var painted = false
            while let layer = layers.popLast() {
                if layer.backgroundColor == surface { painted = true }
                if let text = layer as? CATextLayer, let label = text.string as? String { fonts[label] = text.fontSize }
                layers += layer.sublayers ?? []
            }
            XCTAssertTrue(painted)
            XCTAssertEqual(fonts, ["Row": size, "Sized": 12])
        }
    }

    func testInsetPageTakesRowPressAndSearchInputAtItsSpokenFrames() throws {
        let document = try LoomCompiler.compile("""
            state query = ""
            state enabled = false
            ScrollView {
                VStack(spacing: 0) {
                    HStack { Text("Notifications") }.fillWidth().frame(height: 40).ripple(.accent)
                        .onTap { enabled = !enabled }.accessibility("Notifications", role: "button")
                    SearchField("Search", text: $query).id("search").fillWidth().frame(height: 30)
                    Rect().frame(height: 300)
                }.fillWidth()
            }.fillWidth().fillHeight()
            """)
        let app = LoomApplicationPage(id: "options", document: document, context: context(.light, "options"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 300, height: 220), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        var enabled: LoomApp.Value?
        host.onUpdate = { [weak app] _ in enabled = app?.value(of: "enabled") }
        app.startSources()
        host.setScrollInsets(top: 50, bottom: 12)
        host.layoutSubtreeIfNeeded()
        XCTAssertEqual(app.listHeight(measureOutside: nil), 370)
        for label in ["Notifications", "Search"] {
            host.layoutSubtreeIfNeeded()
            var items = host.accessibilityChildren() as? [LoomAccessibilityElement] ?? []
            for item in items { items += item.accessibilityChildren() as? [LoomAccessibilityElement] ?? [] }
            let item = try XCTUnwrap(items.first { $0.accessibilityLabel() == label }, label)
            let rect = window.convertFromScreen(item.accessibilityFrame())
            XCTAssertGreaterThanOrEqual(host.convert(rect, from: nil).minY, 50)
            let click = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: CGPoint(x: rect.midX, y: rect.midY),
                modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
            XCTAssertTrue(host.acceptsFirstMouse(for: click))
            host.mouseDown(with: click)
            host.mouseUp(with: click)
        }
        XCTAssertEqual(host.session.value(of: "enabled"), .bool(true))
        XCTAssertEqual(enabled, .bool(true))
        host.insertText("language", replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(host.session.value(of: "query"), .string("language"))
    }

    func testTypedLettersHaveTheWeightOfANativeField() throws {
        let document = try LoomCompiler.compile("""
            state query = "language"
            VStack(spacing: 0) {
                SearchField("Search", text: $query).frame(width: 230, height: 30)
                TextField("Name", text: $query).frame(width: 230, height: 30)
                Text("language")
            }
            """)
        let app = LoomApplicationPage(id: "typed", document: document, context: context(.light, "typed"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 230, height: 90), trust: .app)
        defer { app.page?.close() }
        app.startSources()
        app.platformView.updateNow()
        func letters(_ layer: CALayer) -> [CATextLayer] {
            ((layer as? CATextLayer).map { $0.string as? String == "language" ? [$0] : [] } ?? []) + (layer.sublayers ?? []).flatMap(letters)
        }
        func native(_ text: CATextLayer) throws -> Int {
            let layer = CATextLayer()
            (layer.bounds, layer.contentsScale, layer.string, layer.font) = (text.bounds, text.contentsScale, text.string, text.font)
            (layer.fontSize, layer.foregroundColor, layer.alignmentMode) = (text.fontSize, text.foregroundColor, text.alignmentMode)
            (layer.truncationMode, layer.allowsFontSubpixelQuantization) = (text.truncationMode, true)
            return try weight(layer, smooths: true)
        }
        func weight(_ layer: CALayer, smooths: Bool = false) throws -> Int {
            let size = layer.bounds.size
            let context = try XCTUnwrap(CGContext(data: nil, width: Int(size.width) * 2, height: Int(size.height) * 2, bitsPerComponent: 8, bytesPerRow: 0,
                                                  space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            context.scaleBy(x: 2, y: 2)
            context.setShouldSmoothFonts(smooths)
            layer.draw(in: context)
            return try XCTUnwrap(context.makeImage()?.dataProvider?.data as Data?).reduce(0) { $0 + Int($1) }
        }
        let typed = try letters(XCTUnwrap(app.platformView.layer)).filter { $0.truncationMode == .end }
        XCTAssertGreaterThanOrEqual(typed.count, 2)
        for text in typed.prefix(2) {
            XCTAssertGreaterThan(try weight(text), 0)
            XCTAssertEqual(Double(try weight(text)), Double(try native(text)), accuracy: 10)
        }
    }

    func testAListGlidesOnlyWhileItsMomentumRuns() throws {
        let document = try LoomCompiler.compile(#"ScrollView { Rect().frame(width: 240, height: 4000) }.id("feed").fillWidth().fillHeight()"#)
        for lines in [false, true] {
            let app = LoomApplicationPage(id: "glides", document: document, context: context(.light, "glides"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 240, height: 160), trust: .app)
            let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
            defer { app.page?.close(); window.close() }
            app.startSources()
            host.updateNow()
            let place = host.convert(CGPoint(x: 100, y: 80), to: nil)
            func turn(_ made: NSEvent) throws -> (offset: CGFloat, glides: Bool, touched: Bool, rest: CGFloat, jumps: Bool) {
                let event = try XCTUnwrap(made.cgEvent)
                event.location = CGPoint(x: place.x, y: CGDisplayBounds(CGMainDisplayID()).height - place.y)
                host.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: event)))
                for _ in 0 ..< 20 {
                    host.updateNow()
                    RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
                }
                return try XCTUnwrap(host.shownScroll(in: "feed"))
            }
            let turned = try turn(wheel(dy: lines ? -3 : -40, lines: lines))
            XCTAssertGreaterThan(turned.offset, 0)
            XCTAssertFalse(turned.glides, "lines \(lines)")
            XCTAssertFalse(turned.touched)
            let coasts = try turn(wheel(dy: -30, momentum: 2))
            XCTAssertGreaterThan(coasts.offset, turned.offset)
            XCTAssertTrue(coasts.glides)
            XCTAssertFalse(try turn(wheel(momentum: 4)).glides)
        }
    }

    func testAFlingGoesOnInAWrapperBesideARaisedHeader() throws {
        let document = try LoomCompiler.compile(#"""
            state shown = true
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 240, height: 20).zIndex(1)
                if shown { ScrollView { Rect().frame(width: 240, height: 4000) }.id("feed").fillWidth().fillHeight() }
            }.fillWidth().fillHeight()
            """#)
        let app = LoomApplicationPage(id: "fling", document: document, context: context(.light, "fling"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 240, height: 160), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.updateNow()
        let place = host.convert(CGPoint(x: 100, y: 80), to: nil)
        for (distance, phase, momentum) in [(Int32(0), Int64(1), Int64(0)), (-10, 2, 0), (-10, 2, 0), (-10, 2, 0), (0, 4, 0), (-10, 0, 1), (-10, 0, 2), (-10, 0, 2)] {
            let event = try XCTUnwrap(wheel(dy: distance, phase: phase, momentum: momentum, at: ProcessInfo.processInfo.systemUptime).cgEvent)
            event.location = CGPoint(x: place.x, y: CGDisplayBounds(CGMainDisplayID()).height - place.y)
            host.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: event)))
            host.updateNow()
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.016))
        }
        XCTAssertGreaterThan(try XCTUnwrap(host.shownScroll(in: "feed")).offset, 35)
    }

    func testTheHostSetsTheInsetOfPlainFields() throws {
        let document = try LoomCompiler.compile("""
            state name = "language"
            TextField("", text: $name).id("name").frame(width: 230, height: 28)
            """)
        let app = LoomApplicationPage(id: "edit", document: document, context: context(.light, "edit"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 230, height: 28), trust: .app)
        let field = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(field.frame, field)
        defer { app.page?.close(); window.close() }
        app.startSources()
        func left() throws -> CGFloat { ink(try picture(field)) { pixel, _ in pixel.last! > 128 && pixel.dropLast().allSatisfy { $0 < 128 } }.minX }
        let usual = try left()
        field.textFieldInset = 0
        XCTAssertEqual(try left(), usual - 8)
    }

    func testTheHostTurnsTheGlassOfAWaveOff() throws {
        let document = try LoomCompiler.compile("GlassWave(level: 1, rest: 32, seed: 5).frame(width: 200, height: 80)")
        func layers(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(layers) }
        for isOn in [true, false] {
            hold(LoomGlassWaves.enabled, { isOn }) { LoomGlassWaves.enabled = $0 }
            let app = LoomApplicationPage(id: "wave", document: document, context: context(.light, "wave"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app)
            let page = try XCTUnwrap(app.platformView as? LoomMacPageView), window = self.window(page.frame, page)
            defer { app.page?.close(); window.close() }
            app.startSources()
            page.updateNow()
            let shown = layers(try XCTUnwrap(page.layer))
            XCTAssertGreaterThan(shown.count, 1)
            XCTAssertEqual(shown.contains { $0.compositingFilter as? String == "multiplyBlendMode" }, isOn && LoomGlassWaves.available, "\(isOn)")
        }
    }

    func testADirectPagePreparesTheResourcesOfItsRowsAndGivesThemBack() throws {
        let document = try LoomCompiler.compile("""
            state rows = [1, 2, 3]
            ScrollView { List(spacing: 0) { for row in rows key (row) { Text("Row \\(row)").frame(height: 20).id("m\\(row)") } } }.frame(width: 120, height: 200)
            """)
        let app = LoomApplicationPage(id: "rows", document: document, context: context(.light, "rows"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 120, height: 200), trust: .app)
        defer { app.page?.close() }
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        app.startSources()
        host.updateNow()
        var prepared: [Value] = [], retired: [Value] = []
        XCTAssertTrue(host.bindRowResources(prepare: { lifetime, item in
            XCTAssertEqual(lifetime.key, item)
            prepared.append(item)
        }, retire: { retired.append($0.key) }))
        XCTAssertEqual(prepared, [.int(1), .int(2), .int(3)])
        app.set(["rows": .list([.int(2), .int(3), .int(4)])])
        host.updateNow()
        XCTAssertEqual(prepared, [.int(1), .int(2), .int(3), .int(4)])
        XCTAssertEqual(retired, [.int(1)])
        XCTAssertEqual(host.rowPart(key: .int(4), id: "m4")?.frame, CGRect(x: 0, y: 40, width: 120, height: 20))
        XCTAssertFalse(host.bindRowResources(prepare: { _, _ in }, retire: { _ in }))
        app.page?.close()
        XCTAssertEqual(Set(retired.compactMap(\.asInt)), [1, 2, 3, 4])
    }

    func testTheCaretOfAPlainFieldStandsWhereItsTextIsDrawn() throws {
        let cases: [(name: String, text: String, look: String, isMirrored: Bool)] = [
            ("left", "language", "", false), ("mirrored", "language", "", true), ("number", "1.23", "", true),
            ("hebrew", "\u{5E9}\u{5DC}\u{5D5}\u{5DD}", "", true), ("mixed", "abc \u{5E9}\u{5DC}\u{5D5}\u{5DD}", "", true),
            ("mixed left", "abc \u{5E9}\u{5DC}\u{5D5}\u{5DD} de", "", false), ("mixed number", "\u{5E9}\u{5DC} 1 abc", "", true),
            ("affixes", "12", #".prefix("$ ").suffix(" USD")"#, false), ("mirrored affixes", "12", #".prefix("$ ").suffix(" USD")"#, true),
            ("lines", "one two\nthree", ".lineLimit(4)", false), ("mirrored lines", "one two\nthree", ".lineLimit(4)", true),
            ("centered lines", "one two\nthree", #".lineLimit(4).textAlign("center")"#, false),
            ("open line", "one\n", ".lineLimit(4)", false),
            ("masked", "pass", ".secure()", false), ("mirrored masked", "\u{5E9}\u{5DC}ab", ".secure()", true), ("centered masked", "pass", #".secure().textAlign("center")"#, false),
        ]
        for item in cases {
            let document = try LoomCompiler.compile("""
                state name = ""
                TextField("Name", text: $name)\(item.look).id("name").frame(width: 230, height: 90)
                """)
            var mounted: LoomMacPageView?
            let direct = context(.light, "edit")
            let destination = Destination { page, _, values, _ in
                let host = LoomMacPageView(page: page, document: document, context: direct, values: values,
                                           frame: CGRect(x: 0, y: 0, width: 230, height: 90), images: nil)
                try page.attach(host.session)
                mounted = host
            }
            let page = try LoomApp.open(document: "edit", in: destination, values: ["name": .string(item.text)], environment: .init(), events: self)
            let field = try XCTUnwrap(mounted)
            let window = self.window(field.frame, field)
            defer { page.close(); window.close() }
            field.session.activateSources()
            field.apply(.init(direction: item.isMirrored ? .rightToLeft : .leftToRight), context: direct)
            field.updateNow()
            let limit = item.look.contains("suffix") ? 170 : 128
            let still = try picture(field), drawn = ink(still) { pixel, _ in pixel.last! > 128 && pixel.dropLast().allSatisfy { $0 < limit } }
            XCTAssertTrue(window.makeFirstResponder(field))
            XCTAssertTrue(field.send([.int(16), .string("name"), .int(0)]))
            field.updateNow()
            func place(_ range: NSRange) -> CGRect {
                field.convert(window.convertFromScreen(field.firstRect(forCharacterRange: range, actualRange: nil)), from: nil)
            }
            let length = item.text.utf16.count
            let carets = (0 ... length).map { place(NSRange(location: $0, length: 0)) }
            let units = Array(item.text.utf16)
            let text = (0 ..< length).filter { units[$0] != 10 }.reduce(CGRect.null) { $0.union(place(NSRange(location: $1, length: 1))) }
            XCTAssertTrue(carets.allSatisfy { $0.width == 1 }, item.name)
            if item.look.contains("prefix") {
                XCTAssertGreaterThan(text.minX, drawn.minX + 8, item.name)
                XCTAssertLessThan(text.maxX, drawn.maxX - 20, item.name)
            } else {
                XCTAssertEqual(text.minX, drawn.minX, accuracy: 2, item.name)
                XCTAssertEqual(text.maxX, drawn.maxX, accuracy: item.look.contains("secure") ? 3 : 2, item.name)
            }
            XCTAssertLessThanOrEqual(text.minY, drawn.minY, item.name)
            XCTAssertGreaterThanOrEqual(text.maxY, drawn.maxY, item.name)
            for (index, caret) in carets.enumerated() {
                if index == length {
                    let caret = carets[field.selectedRange().location]
                    let painted = ink(try picture(field), over: still) { $0 != $1 }
                    XCTAssertEqual(painted.minX, caret.minX, accuracy: 1, item.name)
                    XCTAssertLessThanOrEqual(painted.width, 2, item.name)
                    XCTAssertEqual(painted.midY, caret.midY, accuracy: 1.5, item.name)
                }
                let point = CGPoint(x: caret.minX, y: caret.midY)
                let hit = field.characterIndex(for: window.convertPoint(toScreen: field.convert(point, to: nil)))
                XCTAssertEqual(hit, index, "\(item.name) \(index)")
                let event = { try XCTUnwrap(NSEvent.mouseEvent(with: $0, location: field.convert(point, to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                              windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)) }
                field.mouseDown(with: try event(.leftMouseDown))
                field.mouseUp(with: try event(.leftMouseUp))
                XCTAssertEqual(field.selectedRange(), NSRange(location: hit, length: 0), "\(item.name) \(index)")
            }
            field.selectAll(nil)
            field.updateNow()
            let marked = ink(try picture(field), over: still) { $0 != $1 }
            XCTAssertEqual(marked.minX, text.minX, accuracy: 1, item.name)
            XCTAssertEqual(marked.maxX, text.maxX, accuracy: item.text.contains("\n") ? 5 : 1, item.name)
            field.doCommand(by: #selector(NSResponder.deleteBackward(_:)))
            field.updateNow()
            let empty = place(NSRange(location: 0, length: 0)).minX
            if !item.look.contains("prefix") { XCTAssertEqual(empty, item.name == "centered lines" ? 115 : item.isMirrored ? 220 : 10, item.name) }
        }
    }

    private func picture(_ host: LoomMacPageView) throws -> CGImage {
        host.updateNow()
        return try XCTUnwrap(LoomLayerSnapshot.image(of: try XCTUnwrap(host.layer), native: (2, LoomRasterSpace.sRGB)))
    }

    private func ink(_ image: CGImage, over other: CGImage? = nil, where counts: (ArraySlice<UInt8>, ArraySlice<UInt8>) -> Bool) -> CGRect {
        let bytes = Array(image.dataProvider!.data! as Data), before = (other ?? image).dataProvider!.data! as Data, was = Array(before)
        var found = CGRect.null
        for y in 0 ..< image.height {
            for x in 0 ..< image.width {
                let at = y * image.bytesPerRow + x * 4
                guard counts(bytes[at ..< at + 4], was[at ..< at + 4]) else { continue }
                found = found.union(CGRect(x: Double(x) / 2, y: Double(image.height - 1 - y) / 2, width: 0.5, height: 0.5))
            }
        }
        return found
    }

    func testMacPageInputClientRangesCommandsAndGeometry() throws {
        let document = try LoomCompiler.compile("""
            state name = ""
            TextField("Name", text: $name).id("name").frame(width: 230, height: 40)
            """)
        let app = LoomApplicationPage(id: "edit", document: document, context: context(.light, "edit"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 260, height: 80), trust: .app)
        let field = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = self.window(field.frame, field)
        defer { app.page?.close(); window.close() }
        app.startSources()
        XCTAssertTrue(window.makeFirstResponder(field))
        XCTAssertTrue(field.send([.int(16), .string("name"), .int(0)]))
        let current = NSRange(location: NSNotFound, length: 0)
        field.insertText(NSAttributedString(string: "abc👋"), replacementRange: current)
        field.setMarkedText("漢", selectedRange: NSRange(location: 0, length: 1), replacementRange: NSRange(location: 1, length: 1))
        XCTAssertEqual(field.markedRange(), NSRange(location: 1, length: 1))
        field.unmarkText()
        var actual = current
        let part = field.attributedSubstring(forProposedRange: NSRange(location: 1, length: 32), actualRange: &actual)
        XCTAssertEqual(part?.string, "漢c👋")
        XCTAssertEqual(actual, NSRange(location: 1, length: 4))
        field.layoutSubtreeIfNeeded()
        let region = field.firstRect(forCharacterRange: NSRange(location: 0, length: 1), actualRange: &actual)
        XCTAssertEqual(actual, NSRange(location: 0, length: 1))
        XCTAssertGreaterThan(region.width, 1)
        XCTAssertLessThan(region.width, 30)
        XCTAssertGreaterThan(region.height, 1)
        XCTAssertEqual(field.characterIndex(for: CGPoint(x: region.maxX, y: region.midY)), 1)
        field.selectAll(nil)
        XCTAssertEqual(field.selectedRange(), NSRange(location: 0, length: 5))
        field.insertText("testing", replacementRange: current)
        field.doCommand(by: #selector(NSResponder.moveLeftAndModifySelection(_:)))
        XCTAssertEqual(field.selectedRange(), NSRange(location: 6, length: 1))
        field.doCommand(by: #selector(NSResponder.deleteBackward(_:)))
        XCTAssertEqual(field.session.value(of: "name"), .string("testin"))
        field.undo(nil)
        XCTAssertEqual(field.session.value(of: "name"), .string("testing"))
        field.redo(nil)
        XCTAssertEqual(field.session.value(of: "name"), .string("testin"))
    }

    func testFirstPageEditorSkipsDisabledFieldsAndKeepsTheActiveSelection() throws {
        let document = try LoomCompiler.compile("""
            state name = ""
            state other = ""
            VStack {
                TextField("Disabled", text: $other).disabled(true)
                TextField("Name", text: $name).background("#FF0000").id("name")
                TextField("Other", text: $other).id("other")
            }
            """)
        var context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { _, _ in nil })
        context.platform.directPage = "fields"
        let app = LoomApplicationPage(id: "fields", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 320, height: 240), trust: .app)
        app.startSources()
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        XCTAssertTrue(app.platformView.hasTextInput)
        XCTAssertFalse(host.isEditable)
        XCTAssertTrue(app.platformView.firstTextInputResponder() === host)
        let current = NSRange(location: NSNotFound, length: 0)
        host.insertText("abc", replacementRange: current)
        XCTAssertEqual(app.value(of: "name"), .string("abc"))
        XCTAssertTrue(host.send([.int(16), .string("other"), .int(0)]))
        host.setMarkedText("あ", selectedRange: NSRange(location: 1, length: 0), replacementRange: current)
        XCTAssertTrue(app.platformView.firstTextInputResponder() === host)
        XCTAssertTrue(host.hasMarkedText())
        host.insertText("あ", replacementRange: current)
        XCTAssertEqual(app.value(of: "other"), .string("あ"))
        host.layoutSubtreeIfNeeded()
        var layers = [try XCTUnwrap(host.layer)]
        while let layer = layers.popLast() {
            XCTAssertNotEqual(layer.backgroundColor?.components, [1, 0, 0, 1])
            layers += layer.sublayers ?? []
        }
    }

    func testResigningTheDirectPageEmptiesThePickerFieldAndTheTextCaret() throws {
        let document = try LoomCompiler.compile("""
            state time = ["hours": 9, "minutes": 5, "seconds": nil]
            state name = ""
            VStack {
                TimePicker(time: time).frame(width: 120, height: 30).id("t")
                TextField("Name", text: $name).id("name").frame(width: 200, height: 40)
            }
            """)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.platform.directPage = "blur"
        let app = LoomApplicationPage(id: "blur", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 260, height: 120), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        let accent = LoomTheme.light.color(nil, default: "accent")
        func fills() -> Int {
            host.layoutSubtreeIfNeeded()
            var layers = [host.layer].compactMap { $0 }, count = 0
            while let layer = layers.popLast() {
                if layer.backgroundColor == accent { count += 1 }
                layers += layer.sublayers ?? []
            }
            return count
        }
        XCTAssertTrue(window.makeFirstResponder(host))
        host.layoutSubtreeIfNeeded()
        XCTAssertTrue(host.send([.int(16), .string("t"), .int(0)]))
        XCTAssertTrue(host.isEditable)
        XCTAssertEqual(fills(), 1)
        XCTAssertTrue(window.makeFirstResponder(nil))
        XCTAssertFalse(host.isEditable)
        XCTAssertEqual(fills(), 0)
        XCTAssertTrue(window.makeFirstResponder(host))
        XCTAssertFalse(host.isEditable)
        XCTAssertEqual(fills(), 0)
        let current = NSRange(location: NSNotFound, length: 0)
        XCTAssertTrue(host.focusField(id: "name", selectAll: false))
        host.insertText("ab", replacementRange: current)
        XCTAssertTrue(window.makeFirstResponder(nil))
        XCTAssertFalse(host.isEditable)
        XCTAssertEqual(app.value(of: "name"), .string("ab"))
        XCTAssertTrue(host.focusField(id: "name", selectAll: false))
        XCTAssertTrue(window.firstResponder === host)
        host.insertText("c", replacementRange: current)
        XCTAssertEqual(app.value(of: "name"), .string("abc"))
    }

    private func showFields(_ source: String, _ body: (LoomApplicationPage, LoomMacPageView, NSWindow, () -> [HostField]) throws -> Void) throws {
        var made: [HostField] = []
        var context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { _, changed in
            made.append(HostField(changed))
            return made.last
        })
        context.measureNativeControl = { _, width in CGSize(width: width, height: 40) }
        context.platform.directPage = "rich"
        let app = LoomApplicationPage(id: "rich", document: try LoomCompiler.compile(source), context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 260, height: 160), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.layoutSubtreeIfNeeded()
        try body(app, host, window) { made }
    }

    func testMacPageHostsTheFieldsOfARichPage() throws {
        try showFields("""
            state note = "one"
            state sent = ""
            VStack {
                Text("Label" + focusedField)
                TextField("Note", text: $note).rich(["entities": []]).id("note").frame(width: 200, height: 40).onTap { sent = note }
            }
            """) { app, host, window, made in
            let control = try XCTUnwrap(made().first)
            XCTAssertTrue(control.field.superview === host)
            XCTAssertEqual(control.field.string, "one")
            XCTAssertEqual(control.field.frame.width, 200)
            func labels(_ layer: CALayer) -> [String] {
                layer === control.field.layer ? [] : ((layer as? CATextLayer)?.string as? String).map { [$0] } ?? [] + (layer.sublayers ?? []).flatMap(labels)
            }
            XCTAssertEqual(labels(try XCTUnwrap(host.layer)).filter { !$0.isEmpty }, ["Label"])

            control.changed(.record(["text": .string("two"), "entities": .list([])]))
            host.layoutSubtreeIfNeeded()
            XCTAssertEqual(app.value(of: "note"), .string("two"))
            XCTAssertEqual(control.field.string, "two")
            control.onSubmit?("two")
            XCTAssertEqual(app.value(of: "sent"), .string("two"))

            XCTAssertTrue(app.platformView.hasTextInput)
            XCTAssertTrue(app.platformView.firstTextInputResponder() === control.field)
            XCTAssertTrue(app.platformView.focusField(id: "note", selectAll: false))
            XCTAssertEqual(app.platformView.focusedFieldId, "note")
            XCTAssertEqual(app.value(of: "$focusedField"), .string("note"))
            XCTAssertTrue(window.makeFirstResponder(host))
            XCTAssertNil(app.platformView.focusedFieldId)
            XCTAssertEqual(app.value(of: "$focusedField"), .string(""))
            XCTAssertEqual(made().count, 1)
        }
    }

    func testMacPageMovesAHostFieldWithItsScrollView() throws {
        try showFields("""
            state note = ""
            VStack {
                Rect().frame(width: 200, height: 30)
                ScrollView {
                    VStack(spacing: 0) {
                        Rect().frame(width: 200, height: 20)
                        TextField("Note", text: $note).rich(["entities": []]).id("note").frame(width: 200, height: 100)
                        Rect().frame(width: 200, height: 200)
                    }
                }.frame(width: 200, height: 40)
            }
            """) { app, host, _, made in
            let control = try XCTUnwrap(made().first), updates = control.updates
            func place() throws -> CGRect {
                let place = try XCTUnwrap(app.platformView.pageRect(id: "note"))
                XCTAssertEqual(control.field.frame.minX, place.minX, accuracy: 1)
                XCTAssertEqual(control.field.frame.minY, place.minY, accuracy: 1)
                XCTAssertNotNil(control.field.layer?.mask)
                return place
            }
            let start = try place()
            XCTAssertTrue(host.reveal(id: "note", animated: false, flash: false))
            host.layoutSubtreeIfNeeded()
            XCTAssertLessThan(try place().minY, start.minY)
            XCTAssertEqual(control.updates, updates)
        }
    }

    func testMacPageHandsTheKeyboardBetweenItsOwnAndHostFields() throws {
        try showFields("""
            state query = ""
            state note = ""
            state pasted = ""
            on paste(id, text) { pasted = id + text }
            VStack {
                Text(focusedField)
                SearchField("Search", text: $query).id("search").frame(width: 200, height: 30)
                VStack { TextField("Note", text: $note).rich(["entities": []]).id("note").frame(width: 200, height: 40) }.id("card")
            }
            """) { app, host, window, made in
            let control = try XCTUnwrap(made().first), end = NSRange(location: NSNotFound, length: 0)
            func check(_ id: String, _ text: String) {
                host.layoutSubtreeIfNeeded()
                XCTAssertEqual(host.focusedFieldId, id)
                XCTAssertEqual(app.value(of: "$focusedField"), .string(id))
                XCTAssertEqual(host.isEditable, id == "search")
                XCTAssertTrue(host.paste(text))
                XCTAssertEqual(app.value(of: "pasted"), .string(id + text))
            }
            XCTAssertTrue(host.focusField(id: "search", selectAll: false))
            check("search", "a")
            XCTAssertTrue(window.makeFirstResponder(control.field))
            check("note", "g")
            for _ in 0..<5 { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1)); host.layoutSubtreeIfNeeded() }
            check("note", "h")
            XCTAssertTrue(host.focusField(id: "search", selectAll: false))
            host.insertText("one", replacementRange: end)
            host.doCommand(by: #selector(NSResponder.insertTab(_:)))
            XCTAssertTrue(control.field === window.firstResponder)
            check("note", "b")
            XCTAssertTrue(host.focusField(id: "search", selectAll: false))
            XCTAssertTrue(host.focusField(id: "card", selectAll: false))
            check("note", "d")
            XCTAssertTrue(host.focusField(id: "search", selectAll: false))
            check("search", "e")
            XCTAssertTrue(window.makeFirstResponder(control.field))
            check("note", "f")
            host.shake(id: "card", silent: true)
            XCTAssertEqual(control.shakes, 1)
            XCTAssertTrue(host.focusField(id: "search", selectAll: false))
            check("search", "c")
            host.insertText("s", replacementRange: end)
            XCTAssertEqual(app.value(of: "query"), .string("ones"))
        }
    }

    func testMacPageComposesOnlyInTheFocusedField() throws {
        let doc = try LoomCompiler.compile("""
            state first = ""
            state last = ""
            VStack {
                TextField("First", text: $first).id("first").frame(width: 200, height: 40)
                TextField("Last", text: $last).id("last").frame(width: 200, height: 40)
            }
            """)
        var host: LoomMacPageView?
        let destination = LoomPlatformView.destination(id: "edit", document: doc, context: context(.light, "edit"),
                                               frame: CGRect(x: 0, y: 0, width: 240, height: 120), trust: .app) { (view: LoomPlatformView) in host = view as? LoomMacPageView }
        let page = try LoomApp.open(document: "edit", in: destination, values: [:], environment: .init(), events: self)
        let field = try XCTUnwrap(host)
        defer { page.close() }
        let current = NSRange(location: NSNotFound, length: 0)
        XCTAssertTrue(field.send([.int(16), .string("first"), .int(0)]))
        field.setMarkedText("a", selectedRange: NSRange(location: 1, length: 0), replacementRange: current)
        XCTAssertTrue(field.hasMarkedText())
        field.insertText("あ", replacementRange: current)
        XCTAssertEqual(field.session.value(of: "first"), .string("あ"))
        XCTAssertFalse(field.hasMarkedText())
        field.setMarkedText("b", selectedRange: NSRange(location: 1, length: 0), replacementRange: current)
        XCTAssertTrue(field.send([.int(16), .string("last"), .int(0)]))
        field.insertText("stale", replacementRange: current)
        XCTAssertEqual(field.session.value(of: "last"), .string(""))
        field.insertText("👋", replacementRange: current)
        XCTAssertEqual(field.selectedRange(), NSRange(location: 2, length: 0))
        field.layoutSubtreeIfNeeded()
        XCTAssertTrue(failures.isEmpty)
    }

    func testPathTextMatchesTheOriginalPageInBothThemesAndAnimatesOnCoreAnimation() throws {
        let still = try LoomCompiler.compile("""
            ZStack(alignment: .topLeading) {
                Text("UQAR EBVW · 0421")
                    .font(size: 13, weight: "semibold")
                    .monospaced()
                    .color(.accent)
                    .lineLimit(1)
                    .frame(width: 240, height: 180)
                    .alongPath(rect: [16, 12, 208, 156], radius: 28, offset: 36, anchor: "center", repeat: 2, tracking: 2, inset: 4, speed: 0)
            }.frame(width: 240, height: 180)
            """)
        let rect = CGRect(x: 0, y: 0, width: 240, height: 180)
        try assertBothPagesDrawAlike("path-text", still, rect) { app in
            let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
            if host.prepareScale(.init(percent: 100, backing: 2)) { host.renderAtNewScale() }
            return [try self.pixels(app)]
        }
        let moving = try LoomCompiler.compile("""
            state tint = "#0052b3"
            ZStack(alignment: .topLeading) {
                Text("UQAR EBVW").font(size: 13).color(tint).frame(width: 240, height: 180)
                    .alongPath(rect: [16, 12, 208, 156], radius: 28, speed: 18)
            }.frame(width: 240, height: 180)
            """)
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let app = LoomApplicationPage(id: "path-moving", document: moving, context: context, initialState: [:], frame: rect, trust: .app)
        defer { app.page?.close() }
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        app.startSources()
        host.updateNow()
        func animatedLetters(in root: CALayer) -> [CALayer] {
            var stack = [root], found = [CALayer]()
            while let layer = stack.popLast() {
                if layer.animation(forKey: TextPathLetters.animationKey) != nil { found.append(layer) }
                stack += layer.sublayers ?? []
            }
            return found
        }
        let root = try XCTUnwrap(host.layer)
        let first = animatedLetters(in: root)
        XCTAssertGreaterThan(first.count, 4)
        for layer in first {
            let move = try XCTUnwrap(layer.animation(forKey: TextPathLetters.animationKey) as? CAKeyframeAnimation)
            XCTAssertEqual(move.repeatCount, .infinity)
            XCTAssertNotNil(layer.animation(forKey: LoomTextPathLayout.rotationAnimationKey))
        }
        try app.page?.update(.init(reducedMotion: true))
        host.updateNow()
        XCTAssertTrue(animatedLetters(in: root).isEmpty)
        XCTAssertTrue(failures.isEmpty)
    }

    func testAudioDocumentMatchesTheOriginalPageInBothThemes() throws {
        let document = try LoomCompiler.compile("""
            import audio
            on chime() { audio.play("builtin:coin") }
            VStack(spacing: 12) {
                Text("Craft").font(size: 18, weight: "semibold").color(.text)
                Rect().fill(.accent).cornerRadius(12).frame(width: 140, height: 48)
                    .sound("builtin:engine", loop: true, volume: 0)
            }.frame(width: 240, height: 180).background(.background).audio(rolloff: 0, range: 240)
            """)
        try assertBothPagesDrawAlike("audio-visual", document, CGRect(x: 0, y: 0, width: 240, height: 180))
        XCTAssertTrue(failures.isEmpty)
    }

    func testShadersMatchTheOriginalPageInBothThemesAndKeepUntrustedLimits() throws {
        let document = try LoomCompiler.compile("""
            VStack(spacing: 10) {
                MetalView("aurora", "#3388ff", "#ff44aa", still: true).frame(width: 180, height: 44)
                HStack(spacing: 12) {
                    ZStack { Rect().fill(.accent).cornerRadius(8).frame(width: 72, height: 36) }
                        .frame(width: 72, height: 36)
                        .layerEffect("identity", passes: [["blur": 3]])
                    ZStack { Rect().fill("#e5484d").cornerRadius(8).frame(width: 72, height: 36) }
                        .frame(width: 72, height: 36)
                        .colorEffect("grayscale", 1)
                }
            }.frame(width: 240, height: 180).background(.background)
            """)
        let rect = CGRect(x: 0, y: 0, width: 240, height: 180)
        func settle() {
            LoomSoftwarePasses.queue.sync {}
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
            LoomSoftwarePasses.queue.sync {}
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        }
        try assertBothPagesDrawAlike("shader-visual", document, rect) { app in
            app.platformView.updateNow()
            settle()
            let layer = try XCTUnwrap(app.platformView.layer)
            let frames = LoomShaders.snapshotFrames(under: [layer])
            defer { LoomLayerTransaction.still { frames.forEach { $0.removeFromSuperlayer() } } }
            let image = try XCTUnwrap(LoomLayerSnapshot.image(of: layer, native: (2, LoomRasterSpace.sRGB)))
            return [try XCTUnwrap(image.dataProvider?.data as Data?)]
        }
        let untrustedDoc = try LoomCompiler.compile("""
            VStack(spacing: 8) {
                MetalView("aurora", "#3388ff", "#ff44aa", still: true).frame(width: 80, height: 40)
                ZStack { Rect().fill("#e5484d").frame(width: 60, height: 24) }.colorEffect("grayscale", 1)
            }.frame(width: 120, height: 90)
            """, trust: .untrusted)
        let context = LoomUIContext(theme: .light, localize: { $0 })
        var mounted: LoomMacPageView?
        let destination = Destination { page, _, values, _ in
            let host = LoomMacPageView(page: page, document: untrustedDoc, context: context, values: values,
                                       frame: CGRect(x: 0, y: 0, width: 120, height: 90), images: nil, trust: .untrusted)
            try page.attach(host.session)
            mounted = host
        }
        let page = try LoomApp.open(document: "untrusted-shader", in: destination, values: [:], environment: .init(), events: self)
        defer { page.close() }
        let host = try XCTUnwrap(mounted)
        host.apply(.init(), context: nil)
        host.updateNow()
        var states = [LoomShaderState]()
        var stack = [try XCTUnwrap(host.layer)]
        while let current = stack.popLast() {
            if let shader = (current as? LoomLayer)?.shader { states.append(shader) }
            stack += current.sublayers ?? []
        }
        XCTAssertEqual(states.count, 2)
        for state in states {
            XCTAssertEqual(state.budget, 0.002)
            XCTAssertNil(state.textureContext)
        }
        page.close()
        for state in states { XCTAssertNil(state.owner?.shader) }
        let elementDoc = try LoomCompiler.compile("""
            HStack(spacing: 8) {
                Rect().fill("#22aa44").frame(width: 24, height: 24).id("swatch")
                MetalView("aurora", "#3388ff", "#ff44aa", still: true, textures: [["element": "swatch"]]).frame(width: 40, height: 24)
                ZStack { Rect().fill("#0000ff").frame(width: 24, height: 24) }.shader("no_such_shader")
            }.frame(width: 140, height: 40)
            """, trust: .app)
        let elementApp = LoomApplicationPage(id: "shader-element", document: elementDoc, context: context, initialState: [:],
                                             frame: CGRect(x: 0, y: 0, width: 140, height: 40), trust: .app)
        defer { elementApp.page?.close() }
        let elementHost = try XCTUnwrap(elementApp.platformView as? LoomMacPageView)
        elementApp.startSources()
        elementHost.updateNow()
        let deadline = Date().addingTimeInterval(2)
        var bound: LoomShaderState?
        while bound?.inputs?.binding(0) == nil, Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            var walk = [try XCTUnwrap(elementHost.layer)]
            while let current = walk.popLast() {
                if let shader = (current as? LoomLayer)?.shader, shader.inputs != nil { bound = shader; break }
                walk += current.sublayers ?? []
            }
        }
        XCTAssertNotNil(bound?.inputs?.binding(0))
        XCTAssertTrue(failures.isEmpty)
    }

    func testADirectPageScrollsByTheTimerOfItsClockWhereThereIsNoDisplayLink() throws {
        let document = try LoomCompiler.compile("""
            ScrollView { VStack(spacing: 0) { for r in range(0, 40) key r { Rect().fill(.accent).frame(height: 40).fillWidth().id("row\\(r)") } } }.fillWidth().fillHeight()
            """)
        let frame = CGRect(x: 0, y: 0, width: 200, height: 200), rate = LoomFrameClock.benchRate, visible = LoomFrameClock.assumeVisible
        (LoomFrameClock.benchRate, LoomFrameClock.assumeVisible) = (60, true)
        defer { (LoomFrameClock.benchRate, LoomFrameClock.assumeVisible) = (rate, visible) }
        let app = LoomApplicationPage(id: "timer", document: document, context: context(.light, "timer"), initialState: [:], frame: frame, trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = window(frame, host)
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.updateNow()
        var offsets: [CGFloat] = []
        host.followPageScroll { offsets.append($0.scrollOffset.y) }
        XCTAssertTrue(host.reveal(id: "row30", animated: true, flash: false))
        var seen = -1
        while offsets.count != seen {
            seen = offsets.count
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.3))
        }
        XCTAssertGreaterThan(offsets.count, 5)
        XCTAssertEqual(offsets.last, 1120)
    }

    func testAHostKnowsThatTheKeyboardMovedTheList() throws {
        let document = try LoomCompiler.compile("""
            ScrollView { VStack(spacing: 0) { for r in range(0, 40) key r { Rect().fill(.accent).frame(height: 40).fillWidth().id("row\\(r)") } } }.fillWidth().fillHeight()
            """)
        let app = LoomApplicationPage(id: "keyboard", document: document, context: context(.light, "keyboard"), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
        let host = try XCTUnwrap(app.platformView), window = self.window(host.frame, host)
        defer { app.page?.close(); window.close() }
        XCTAssertTrue(host is LoomMacPageView)
        app.startSources()
        host.updateNow()
        var moves: [Bool] = []
        host.followPageScroll { [weak host] _ in moves.append(host?.isScrolledByReveal == true) }
        host.revealMinimalWhenReady(id: "row12", edge: "top", previous: nil)
        for _ in 0 ..< 100 where moves.isEmpty { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
        host.updateNow()
        XCTAssertEqual(Set(moves), [true])
        moves = []
        host.scrollPage(to: 0, animated: false)
        host.updateNow()
        XCTAssertEqual(moves, [false])
    }

    func testAMovingPictureOfADirectPagePlaysAndTellsItsPageAsOnTheOriginalPage() throws {
        let old = (LoomFrames.source, LoomFrameClock.assumeVisible, LoomFramesLayer.reducesMotion), source = Frames()
        defer { (LoomFrames.source, LoomFrameClock.assumeVisible, LoomFramesLayer.reducesMotion) = old }
        (LoomFrames.source, LoomFrameClock.assumeVisible, LoomFramesLayer.reducesMotion) = (source, true, { false })
        let document = try LoomCompiler.compile("""
            state told = []
            VStack(spacing: 400) {
                Media("frames:seen:once").frame(width: 20, height: 20).onChange { told = told + ["seen " + newValue.event] }.id("seen")
                Media("frames:below:once").frame(width: 20, height: 20).onChange { told = told + ["below " + newValue.event] }.id("below")
            }.frame(width: 80, height: 440, alignment: .topLeading)
            """, trust: .app)
        var heard: [[String]] = []
        for original in [true, false] {
            let app = LoomApplicationPage(id: "frames", document: document, context: context(.light, original ? nil : "frames"), initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
            let window = window(CGRect(x: 0, y: 0, width: 80, height: 80), app.platformView)
            defer { app.page?.close(); window.close() }
            XCTAssertTrue(app.platformView is LoomMacPageView)
            app.startSources()
            app.platformView.updateNow()
            var told: [String] { app.platformView.value(of: "told")?.asList?.compactMap(\.asString) ?? [] }
            let limit = Date(timeIntervalSinceNow: 5)
            while !told.contains("seen end"), Date() < limit {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
                app.platformView.updateNow()
            }
            heard.append(told.filter { $0.hasPrefix("seen") || $0 == "below end" })
        }
        XCTAssertEqual(heard, [["seen load", "seen end"], ["seen load", "seen end"]])
    }

    func testADirectPageNeverCutsWhatStandsOutsideItsFrame() throws {
        let app = LoomApplicationPage(id: "outside", document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), context: context(.light, "outside"),
                                      initialState: [:], frame: CGRect(x: 40, y: 40, width: 60, height: 60), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        let window = window(frame, NSView(frame: frame))
        defer { app.page?.close(); window.close() }
        window.contentView?.addSubview(host)
        app.startSources()
        host.updateNow()
        host.setFrameSize(CGSize(width: 80, height: 60))
        window.display()
        XCTAssertFalse(host.clipsToBounds)
        XCTAssertEqual(host.layer?.masksToBounds, false)
    }
}

private final class Frames: LoomFrameSource {
    func open(_ key: String, reply: @escaping @Sendable (LoomFrameInfo?) -> Void) { reply(LoomFrameInfo(width: 8, height: 8, frames: 4, rate: 30)) }
    func frames(_ key: String, first: Int, count: Int, step: Int, width: Int, height: Int, reply: @escaping @Sendable (LoomFrameBytes?) -> Void) {
        reply(LoomFrameBytes(rowBytes: width * 4, data: [UInt8](repeating: 255, count: width * 4 * height * count)))
    }
    func close(_ key: String) {}
}

private final class HostField: LoomNativeTextInput {
    let field = NSTextView()
    let changed: (LoomApp.Value) -> Void
    var onSubmit: ((String) -> Void)?
    var view: NSView { field }
    var responder: NSResponder? { field }

    private(set) var updates = 0

    init(_ changed: @escaping (LoomApp.Value) -> Void) { self.changed = changed }

    func update(_ element: Element, theme: LoomTheme, animated: Bool) { (field.string, updates) = (element.style.text, updates + 1) }
    private(set) var shakes = 0
    func shake() { shakes += 1 }
}
