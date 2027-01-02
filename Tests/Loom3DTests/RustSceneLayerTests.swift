import AppKit
import Loom3D
import LoomApp
import LoomCompiler
import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest

private final class SceneSilentEvents: PageEvents {
    func ready(_ page: Page) {}
    func action(_ page: Page, name: String, arguments: [LoomApp.Value]) {}
    func call(_ page: Page, request: Request, library: String, function: String, arguments: [LoomApp.Value]) {}
    func mediaNeeded(_ page: Page, ticket: Ticket, source: String, request: MediaRequest) {}
    func mediaReleased(_ page: Page, ticket: Ticket) {}
    func failed(_ page: Page, failure: PageFailure) {}
}

final class RustSceneLayerTests: XCTestCase {
    override func setUp() {
        super.setUp()
        Loom3D.install()
    }

    private func open(_ source: String) throws -> (view: LoomMacPageView, window: NSWindow) {
        let view = LoomMacPageView.chrome(try LoomCompiler.compile(source), context: .init(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = view
        window.orderFrontRegardless()
        addTeardownBlock { window.close() }
        update(view)
        return (view, window)
    }

    private func update(_ view: LoomMacPageView) {
        view.updateNow()
        view.layer?.sublayers?.forEach { $0.layoutIfNeeded() }
        CATransaction.flush()
    }

    func testEverySceneIsShownByTheRustPage() throws {
        for content in ["Mesh(.box)", "Model(\"star.glb\")", "Emitter3D(image: \"resource:particles.png\", rate: 10)",
                        "Panel3D(.texture, width: 2) { Rect().frame(width: 40, height: 40) }"] {
            let view = try open("Scene3D(shadows: false) { \(content) }.frame(width: 200, height: 120)").view
            XCTAssertNotNil(view.session.handle, content)
            XCTAssertTrue(view.isCommitted, content)
        }
    }

    @available(macOS 14.0, *)
    func testDirectPagesTellTheTimeOfTheirSceneAndTakeItsActions() throws {
        let document = try LoomCompiler.compile("""
            import g3d
            state time = -1.0
            state ticks = 0
            state place = nil
            on tick(dt) { ticks += 1; time = g3d.time() }
            on ask() { time = g3d.time(); place = g3d.position("ball") }
            on move() { g3d.place("ball", 1, 2, 3) }
            Scene3D(shadows: false) { Mesh(.sphere).body3d(.custom, mass: 1, linearDamping: 0).id("ball") }.frame(width: 200, height: 120)
            """)
        let rate = LoomFrameClock.benchRate, visible = LoomFrameClock.assumeVisible
        LoomFrameClock.benchRate = 60
        LoomFrameClock.assumeVisible = true
        defer { LoomFrameClock.benchRate = rate; LoomFrameClock.assumeVisible = visible }
        for choice in ["off", "world"] {
            var context = LoomUIContext(theme: .light, localize: { $0 })
            context.platform.directPage = choice == "off" ? nil : choice
            let app = LoomApplicationPage(id: "world", document: document, context: context, initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 120), trust: .app)
            XCTAssertTrue(app.platformView is LoomMacPageView)
            let host = try XCTUnwrap(app.platformView)
            let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = host
            window.orderFrontRegardless()
            defer { app.page?.close(); window.close() }
            app.startSources()
            let deadline = Date().addingTimeInterval(5)
            repeat { host.updateNow(); RunLoop.main.run(until: Date().addingTimeInterval(0.02)) } while (app.value(of: "time")?.asDouble ?? 0) <= 0.05 && Date() < deadline
            XCTAssertGreaterThan(app.value(of: "ticks")?.asInt ?? 0, 0, choice)
            XCTAssertGreaterThan(app.value(of: "time")?.asDouble ?? 0, 0.05, choice)
            app.handle("move")
            host.updateNow()
            app.handle("ask")
            let place = app.value(of: "place")?.asList?.compactMap(\.asDouble) ?? []
            XCTAssertEqual(place.map { $0.rounded() }, [1, 2, 3], choice)
        }
    }

    func testOnlyDocumentsOfTheAppReadItsModels() throws {
        var asked: Set<String> = []
        Loom3D.modelLoader = { name, _ in asked.insert(name) }
        defer { Loom3D.modelLoader = nil }
        for (trust, seconds) in [(LoomTrust.user, 0.5), (.app, 5)] {
            let document = try LoomCompiler.compile("Scene3D(shadows: false) { Model(\"\(trust).glb\") }.frame(width: 200, height: 120)")
            let app = LoomApplicationPage(id: "model", document: document, context: .init(theme: .light, localize: { $0 }), initialState: [:], frame: CGRect(x: 0, y: 0, width: 400, height: 300), trust: trust)
            if trust != .app { XCTAssertNil(app.platformView); continue }
            let view = try XCTUnwrap(app.platformView as? LoomMacPageView)
            app.startSources()
            update(view)
            let deadline = Date().addingTimeInterval(seconds)
            while asked.isEmpty, Date() < deadline {
                RunLoop.main.run(until: Date().addingTimeInterval(0.01))
                update(view)
            }
        }
        XCTAssertEqual(asked, ["app.glb"])
    }

    func testAViewModelSourceOwnsBothHitsAndMisses() throws {
        final class Models: LoomModelAssetSource {
            let modelAssetScope = "local"
            func modelPayloadData(named name: String) -> Data? {
                name == "here" ? Data([1, 2, 3]) : nil
            }
        }
        let previous = Loom3D.modelLoader
        defer { Loom3D.modelLoader = previous }
        Loom3D.modelLoader = { _, _ in XCTFail("An explicit source must not fall through to the app") }
        for trust in [LoomTrust.app, .user] {
            let (page, view, _) = try openDirect("Scene3D(shadows: false) { Mesh(.box) }", trust: trust, models: Models())
            defer { page.close() }
            let load = try XCTUnwrap(view.sceneModel)
            var answers: [Data?] = []
            load("here") { answers.append($0) }
            load("missing") { answers.append($0) }
            XCTAssertEqual(answers, [Data([1, 2, 3]), nil])
            withExtendedLifetime(view) {}
        }
    }

    private func openDirect(_ source: String, trust: LoomTrust, models: LoomModelAssetSource? = nil) throws -> (page: Page, view: LoomMacPageView, window: NSWindow) {
        let document = try LoomCompiler.compile(source, trust: trust)
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let events = SceneSilentEvents()
        var built: LoomMacPageView?
        let destination = Destination { page, _, values, _ in
            let view = LoomMacPageView(page: page, document: document, context: context, values: values, frame: CGRect(x: 0, y: 0, width: 400, height: 300), images: nil, models: models, trust: trust)
            try page.attach(view.session) { _ in }
            built = view
        }
        let page = try Page("scene-direct", destination, [:], .init(), events)
        let view = try XCTUnwrap(built)
        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = view
        window.orderFrontRegardless()
        addTeardownBlock { page.close(); window.close() }
        view.updateNow()
        view.layer?.sublayers?.forEach { $0.layoutIfNeeded() }
        CATransaction.flush()
        return (page, view, window)
    }

    func testOnlyDirectDocumentsOfTheAppReadItsModels() throws {
        var asked: Set<String> = []
        let previous = Loom3D.modelLoader
        Loom3D.modelLoader = { name, _ in asked.insert(name) }
        defer { Loom3D.modelLoader = previous }
        for (trust, seconds) in [(LoomTrust.untrusted, 0.4), (.user, 0.4), (.app, 5)] {
            let (page, view, _) = try openDirect("Scene3D(shadows: false) { Model(\"\(trust).glb\") }.frame(width: 200, height: 120)", trust: trust)
            defer { page.close() }
            let deadline = Date().addingTimeInterval(seconds)
            while asked.isEmpty, Date() < deadline {
                RunLoop.main.run(until: Date().addingTimeInterval(0.01))
                view.updateNow()
                view.layer?.sublayers?.forEach { $0.layoutIfNeeded() }
                CATransaction.flush()
            }
        }
        XCTAssertEqual(asked, ["app.glb"])
    }

    func testADirectPageModelSourceOwnsBothHitsAndMisses() throws {
        final class Models: LoomModelAssetSource {
            let modelAssetScope = "local"
            func modelPayloadData(named name: String) -> Data? {
                name == "here" ? Data([1, 2, 3]) : nil
            }
        }
        let previous = Loom3D.modelLoader
        defer { Loom3D.modelLoader = previous }
        Loom3D.modelLoader = { _, _ in XCTFail("An explicit source must not fall through to the app") }
        for trust in [LoomTrust.untrusted, .user, .app] {
            let (page, view, _) = try openDirect("Scene3D(shadows: false) { Mesh(.box) }.frame(width: 200, height: 120)", trust: trust)
            defer { page.close() }
            let host: any LoomPageView = view
            host.models = Models()
            let load = try XCTUnwrap(view.sceneModel)
            var answers: [Data?] = []
            load("here") { answers.append($0) }
            load("missing") { answers.append($0) }
            XCTAssertEqual(answers, [Data([1, 2, 3]), nil])
        }
    }

    func testGameKeysReachTheSceneOnceOnPressAndRelease() throws {
        let (view, window) = try open("""
        state keys = []
        on key(name, down) { keys = keys + [[name, down]] }
        Scene3D(shadows: false) { Mesh(.box) }.frame(width: 200, height: 120)
        """)
        for down in [true, false] {
            let event = try XCTUnwrap(NSEvent.keyEvent(with: down ? .keyDown : .keyUp, location: .zero, modifierFlags: [],
                                                        timestamp: 0, windowNumber: window.windowNumber, context: nil,
                                                        characters: "w", charactersIgnoringModifiers: "w", isARepeat: false, keyCode: 13))
            if down { view.keyDown(with: event) } else { view.keyUp(with: event) }
        }
        XCTAssertEqual(view.runtime.value(of: "keys"), .list([.list([.string("w"), .bool(true)]), .list([.string("w"), .bool(false)])]))
    }

    func testOnlyTheSceneThatTookThePressReceivesTheDragAndRelease() throws {
        let (view, window) = try open("""
        state turns = 0
        state taps = 0
        on tap3d(id, x, y, z) { taps += 1 }
        HStack(spacing: 0) {
            Button("Other") {}.frame(width: 100, height: 300)
            Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {
                Mesh(.box).size(2).id("cube")
            }.frame(width: 300, height: 300).onDrag { turns += 1 }.onLook { }
        }
        """)
        func mouse(_ type: NSEvent.EventType, _ x: CGFloat) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(CGPoint(x: x, y: 150), to: nil), modifierFlags: [],
                                             timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                                             context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        }
        view.mouseDown(with: try mouse(.leftMouseDown, 250))
        view.mouseDown(with: try mouse(.leftMouseDown, 50))
        view.mouseDragged(with: try mouse(.leftMouseDragged, 300))
        view.mouseUp(with: try mouse(.leftMouseUp, 250))
        update(view)
        XCTAssertEqual(view.runtime.value(of: "turns")?.asInt, 0)
        XCTAssertEqual(view.runtime.value(of: "taps")?.asInt, 0)
        view.mouseDown(with: try mouse(.leftMouseDown, 250))
        view.mouseDragged(with: try mouse(.leftMouseDragged, 300))
        view.mouseUp(with: try mouse(.leftMouseUp, 300))
        update(view)
        XCTAssertGreaterThan(view.runtime.value(of: "turns")?.asInt ?? 0, 0)
        XCTAssertEqual(view.runtime.value(of: "taps")?.asInt, 0)
        view.mouseDown(with: try mouse(.leftMouseDown, 250))
        view.mouseUp(with: try mouse(.leftMouseUp, 250))
        update(view)
        XCTAssertEqual(view.runtime.value(of: "taps")?.asInt, 1)
    }

    func testUnchangedHoverGivesTheHostNoUpdate() throws {
        let view = try open("""
        state hits = 0
        on hover3d(id, x, y, z) { hits += 1 }
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10])) {
            Mesh(.box).size(2).id("cube")
        }.frame(width: 400, height: 300)
        """).view
        let window = try XCTUnwrap(view.window)
        for x in [200, 201] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: view.convert(CGPoint(x: x, y: 150), to: nil), modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 0, pressure: 0))
            let renders = view.renderPasses
            view.mouseMoved(with: event)
            if x == 201 { XCTAssertEqual(view.renderPasses, renders) }
        }
        XCTAssertEqual(view.runtime.value(of: "hits")?.asInt, 1)
    }

    func testControlAndRightClicksDoNotTapAScene() throws {
        let (view, window) = try open("""
        state taps = 0
        state menus = 0
        on tap3d(id, x, y, z) { taps += 1 }
        Scene3D(camera: .perspective(fov: 40, position: [0, 6, 8], target: [0, 0, 0]), shadows: false) {
            Mesh(.plane).size([20, 1, 20]).id("ground")
        }.frame(width: 400, height: 300).onMenu { menus += 1 }
        """)
        func event(_ type: NSEvent.EventType, _ flags: NSEvent.ModifierFlags = []) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(CGPoint(x: 200, y: 180), to: nil), modifierFlags: flags,
                                             timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                                             eventNumber: 0, clickCount: 1, pressure: 1))
        }
        view.mouseDown(with: try event(.leftMouseDown, .control))
        view.mouseUp(with: try event(.leftMouseUp, .control))
        XCTAssertEqual(view.runtime.value(of: "menus")?.asInt, 1)
        view.rightMouseDown(with: try event(.rightMouseDown))
        view.rightMouseUp(with: try event(.rightMouseUp))
        update(view)
        XCTAssertEqual(view.runtime.value(of: "menus")?.asInt, 2)
        XCTAssertEqual(view.runtime.value(of: "taps")?.asInt, 0)
        view.mouseDown(with: try event(.leftMouseDown))
        view.mouseUp(with: try event(.leftMouseUp))
        update(view)
        XCTAssertEqual(view.runtime.value(of: "taps")?.asInt, 1)
    }
}
