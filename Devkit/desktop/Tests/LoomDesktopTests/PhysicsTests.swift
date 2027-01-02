@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomUI
import LoomCompiler
@testable import LoomCore
import LoomNavigation
import XCTest

final class PhysicsTests: SteppedScreenTestCase {
    override var size: CGSize { CGSize(width: 320, height: 480) }
    override var holdsClock: Bool { true }

    override func setUp() { super.setUp(); prepareDesktopText() }

    private func stats(_ screen: Screen) throws -> (worlds: Int, bodies: Int, steps: Int, updates: Int, held: Bool, running: Bool) {
        var r = try XCTUnwrap(screen.hostedPage?.observe([.string("physicsStats")]))
        return try (XCTUnwrap(r.count()), XCTUnwrap(r.count()), Int(XCTUnwrap(r.integer(8))), Int(XCTUnwrap(r.integer(8))), XCTUnwrap(r.byte()) == 1, XCTUnwrap(r.byte()) == 1)
    }

    private func shot(_ source: String, _ prepare: (Screen) -> Void = { _ in }) throws -> Data {
        let screen = try open(source)
        prepare(screen)
        return try paintedData(size) { scale in screen.frame(self.size, scale: scale, time: self.time) }
    }

    private let fragile = "Rect().fill(\"#ff0000\").frame(width: 32, height: 32).offset(x: 40, y: 20).body(.breakable, breakImpulse: 0.005)"

    private func shattered(_ children: String, _ style: String) throws -> Data {
        try shot("Physics(gravity: [0, 1000]) { \(children) }.frame(width: 320, height: 480)\(style)") { screen in
            screen.painter.keyWindow = { true }
            run(screen, 2)
        }
    }

    func testABrokenBodyCutsNoHoleInDust() throws {
        let post = "Rect().frame(width: 20, height: 20).offset(x: 200, y: 200)"
        let dust = ".particles(style: \"spoiler\", revealed: false)"
        XCTAssertEqual(try shattered("\(fragile)\n\(post)", dust), try shattered(post, dust))
    }

    func testAGameGoesOnWhenItsWindowComesBack() throws {
        DesktopStage.install()
        defer {
            LoomView.makeSurface = nil
            LoomHostMotion.onNeedsFrame = nil
        }
        let view = LoomView(document: try LoomCompiler.compile("""
        Physics(continuous: true, gravity: [0, 0], bounds: true) {
            Circle().frame(width: 20, height: 20).offset(x: 40, y: 40).body(.dynamic, velocity: [60, 0]).id("ball")
        }.frame(width: 320, height: 480)
        """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .user, rendersInitially: false)
        view.effectBudget = .pluginGame
        let screen = try XCTUnwrap(view.surface as? Screen)
        let window = TestRenderWindow()
        window.screen = screen
        hold(RenderWindows.all, [window]) { RenderWindows.all = $0 }
        var isKey = false
        screen.painter.isActive = { true }
        screen.painter.keyWindow = { isKey }
        screen.clock.uptime = { 0 }
        view.updateNow()
        run(screen, 0.1)
        for shown in [false, true, false, true] {
            isKey = shown
            run(screen, 0.2)
            XCTAssertEqual(try stats(screen).running, shown)
        }
        screen.painter.isActive = { false }
        run(screen, 0.2)
        XCTAssertFalse(try stats(screen).running)
        screen.painter.isActive = { true }
        window.screen = nil
        run(screen, 0.2)
        XCTAssertFalse(try stats(screen).running)
        window.screen = screen
        run(screen, 0.2)
        XCTAssertTrue(try stats(screen).running)
    }
}
