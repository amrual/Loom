import CLoomHost
@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomCore
@testable import LoomNavigation
import LoomUI
import XCTest

extension Desktop {
    static func endDocuments() {
        window.menu?.close()
        LoomView.setInterfaceRightToLeft(false)
        (screen, window.stage) = (nil, nil)
    }

    static func open(_ screen: Screen) throws -> Screen {
        DesktopStage.install()
        let host = LoomViewWindow(size: screen.initialSize), stage = try DesktopStage(host, title: screen.title), usual = LoomView.makeSurface
        screen.keepsTheme = true
        LoomView.makeSurface = { _ in screen }
        defer { LoomView.makeSurface = usual }
        let view = LoomView(document: screen.document, context: LoomUIContext(theme: .light, localize: { [weak screen] in screen?.localized($0) ?? $0 }),
                            trust: screen.runtime.trust, startsSources: false, rendersInitially: false, layoutDirection: screen.rightToLeft ? .rightToLeft : .leftToRight)
        view.backgroundToken = "clear"
        LoomView.setInterfaceRightToLeft(screen.rightToLeft)
        view.frame = host.root.bounds
        view.autoresizingMask = [.width, .height]
        host.root.addSubview(view)
        host.makeFirstResponder(view)
        stage.show()
        return stage.screen
    }

    static func leaveStage() {
        endDocuments()
        (LoomView.makeSurface, LoomHostMotion.now, LoomHostMotion.onNeedsFrame) = (nil, { LoomHostClock.now }, nil)
    }
}

class DocumentsCase: XCTestCase {
    var folder = URL(fileURLWithPath: NSTemporaryDirectory())
    var size = CGSize(width: 480, height: 640)
    var time = 0.0
    var notes: [String] = []

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder.appendingPathComponent("inner"), withIntermediateDirectories: true)
        Log.record = { self.notes.append($0) }
        time = HeldClock.start
    }

    override func tearDownWithError() throws {
        for (id, window) in Desktop.windows where id != 0 {
            window.perform { Desktop.endDocuments() }
            window.ended()
            Desktop.windows[id] = nil
        }
        Desktop.window = Desktop.main
        Desktop.endDocuments()
        LoomHostMotion.now = { self.time }
        time = HeldClock.start
        LoomHostMotion.advance(to: time)
        (Log.record, LoomStandardLibrary.reduceMotionOverride) = (nil, nil)
        HeldClock.letGo()
        try FileManager.default.removeItem(at: folder)
    }

    var page: Screen? { Desktop.stage?.embeddedScreens.first }

    func path(_ name: String) -> String { folder.appendingPathComponent(name + ".loom").path }

    func write(_ name: String, _ source: String) throws { try source.write(toFile: path(name), atomically: true, encoding: .utf8) }

    func start(_ name: String = "page", _ options: [String] = []) throws {
        Desktop.endDocuments()
        Desktop.screen = try Desktop.open(Screen(Options([path(name)] + options)))
        LoomHostMotion.now = { self.time }
        draw()
    }

    func draw(after seconds: Double = 0) {
        time += seconds
        frame(Float(size.width), Float(size.height), 1, time)
    }

    func rest() { draw(); draw(after: 0.5); draw() }

    func send(_ events: @escaping () -> Void) {
        let window = Desktop.window
        guard let page = window.perform({ window.lead() }) else { return XCTFail("the window leads no page") }
        loom_host_open_window(window.id, "Loom", Float(size.width), Float(size.height), false, false, page)
        var isSent = false
        XCTAssertNoThrow(try captureData(size, step: { _ in
            guard !isSent else { return false }
            isSent = true
            events()
            return true
        }))
    }

    func move(to p: CGPoint, held: Bool = false) {
        send { loom_host_send_mouse(held ? 3 : 0, Float(p.x), Float(p.y), false, 1) }
        draw()
    }

    func pan(_ dx: Float, _ dy: Float = 0, at p: CGPoint = CGPoint(x: 240, y: 400)) {
        if let clock = Desktop.screen?.clock, clock.uptime() != 0 {
            clock.uptime = { 0 }
            draw()
        }
        send { loom_host_send_scroll(Float(p.x), Float(p.y), dx, dy) }
        draw(after: 0.01)
    }

    func click(_ p: CGPoint, button: UInt32 = 0, clicks: UInt32 = 1) {
        send { for kind: UInt32 in 0...2 { loom_host_send_mouse(kind, Float(p.x), Float(p.y), button == 1, clicks) } }
        draw()
    }

    func tap(_ id: String) throws { click(try XCTUnwrap(Desktop.holder(of: id)).tapPoint(id)) }

    func press(_ name: String, _ modifiers: UInt32 = 0, after seconds: Double = 0) throws {
        _ = try XCTUnwrap(Screen.keys.firstIndex(of: name), name)
        let held: [(UInt32, String)] = [(1, "shift-"), (2, "ctrl-"), (4, "alt-"), (8, "cmd-")]
        let stroke = held.filter { modifiers & $0.0 != 0 }.map(\.1).joined() + name
        send { XCTAssertTrue(loom_host_send_key(HostKeystroke.name(stroke), false, false), stroke) }
        draw(after: seconds)
    }

    func element(_ id: String) throws -> Element { try XCTUnwrap(XCTUnwrap(Desktop.holder(of: id)).element(withId: id), id) }

    func shot(_ name: String, _ steps: String...) throws -> Data {
        let picture = folder.appendingPathComponent("picture.png"), options = try Options([path(name)] + steps + ["--shot", picture.path]), ahead = Desktop.ahead
        defer { Desktop.ahead = ahead }
        Desktop.endDocuments()
        XCTAssertTrue(try Desktop.run(Desktop.open(Screen(options)), options))
        return try Data(contentsOf: picture)
    }

    func place(_ id: String) throws -> CGRect {
        let document = try XCTUnwrap(Desktop.holder(of: id)), e = try element(id)
        return document.window(e).then(document.placement).bounds(CGRect(origin: .zero, size: e.frame.size))
    }
}

func elementID(_ node: Access.Node) -> String? {
    guard let owner = node.owner as? RustHostedPage else { return node.element.style.id }
    var answer = node.hostedInstance.flatMap { owner.observe([.string("elementName"), .int(Int(truncatingIfNeeded: $0))]) }
    return answer?.text()
}
