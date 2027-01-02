@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
@testable import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class DrawerDesktopTests: OpenStageTestCase {
    private let size = CGSize(width: 800, height: 500)
    private var now = 0.0
    private var savedReduce: (() -> Bool)!

    override func setUpWithError() throws {
        try super.setUpWithError()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        savedReduce = LoomDrawer.reducesMotion
        LoomDrawer.reducesMotion = { false }
        now = max(LoomHostClock.now, LoomHostMotion.latest)
        LoomHostMotion.now = { [unowned self] in now }
        window = LoomViewWindow(size: size)
        stage = try DesktopStage(window, title: "Drawer")
        stage.show()
        stage.screen.clock.uptime = { [unowned self] in now }
        stage.draw(in: size, at: now)
    }

    override func tearDown() {
        LoomDrawer.reducesMotion = savedReduce
        LoomHostMotion.advance(to: now + 1000)
        LoomHostMotion.now = { LoomHostClock.now }
        super.tearDown()
    }

    private func page() throws -> LoomView {
        LoomView(document: try LoomCompiler.compile("Rect().fill(\"#FF0000\").fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false)
    }

    private func drawer(_ curve: String = "desktop", rightToLeft: Bool = false) throws -> LoomDrawer {
        let drawer = LoomDrawer(content: try page(), motion: .named(curve, milliseconds: 200))
        drawer.rightToLeft = rightToLeft
        screen(drawer).clock.uptime = { [unowned self] in now }
        return drawer
    }

    private func screen(_ drawer: LoomDrawer) -> Screen { drawer.view.surface as! Screen }

    private func pass(_ seconds: Double) {
        let frames = max(1, Int((seconds * 100).rounded()))
        for _ in 0 ..< frames {
            now += seconds / Double(frames)
            LoomHostMotion.advance(to: now)
            stage.draw(in: size, at: now)
        }
    }

    private func press(_ point: CGPoint) {
        sendLed { for kind: UInt32 in [0, 1, 2] { loom_host_send_mouse(kind, Float(point.x), Float(point.y), false, 1) } }
    }

    private func type(_ text: String, isNamed: Bool = false) {
        sendLed { _ = loom_host_send_key(text, !isNamed, false) }
    }

    private func shade(_ drawer: LoomDrawer) throws -> Double {
        let shot = try XCTUnwrap(TestPNG.decode(paintedData(size) { [unowned self] _ in stage.draw(in: size, at: now) })), x = drawer.rightToLeft ? 100 : 700
        return 1 - Double(shot.rgba[(250 * shot.width + x) * 4]) / 255
    }

    func testThePanelSlidesInOverADarkLayer() throws {
        for rightToLeft in [false, true] {
            let drawer = try drawer(rightToLeft: rightToLeft), closed: CGFloat = rightToLeft ? 800 : -304, open: CGFloat = rightToLeft ? 496 : 0
            drawer.present(in: window.root)
            stage.draw(in: size, at: now)
            XCTAssertEqual(drawer.panelFrame, CGRect(x: open, y: 0, width: 304, height: 500))
            XCTAssertEqual(drawer.content.shownFrame.minX, closed, accuracy: 0.01)
            XCTAssertEqual(try shade(drawer), 0, accuracy: 0.004)
            var parts: [Double] = []
            for _ in 0 ..< 10 {
                pass(0.02)
                parts.append(Double((drawer.content.shownFrame.minX - closed) / (open - closed)))
                XCTAssertEqual(try shade(drawer) / 0.32, parts[parts.count - 1], accuracy: 0.02)
            }
            XCTAssertEqual(parts, parts.sorted())
            XCTAssertTrue(parts[4] > 0.5 && parts[4] < 1)
            pass(0.01)
            XCTAssertEqual(drawer.content.shownFrame, drawer.panelFrame)
            XCTAssertEqual(try shade(drawer), 0.32, accuracy: 0.004)
            drawer.dismiss()
            for _ in 0 ..< 10 {
                pass(0.02)
                XCTAssertEqual(try shade(drawer) / 0.32, Double((drawer.content.shownFrame.minX - closed) / (open - closed)), accuracy: 0.02)
            }
            pass(0.02)
            XCTAssertNil(drawer.view.superview)
        }
    }

    func testTheShadeStartsWithThePanelWhenTheFirstFrameIsLate() throws {
        let drawer = try drawer()
        drawer.present(in: window.root)
        now += 0.03
        for _ in 0 ..< 5 {
            pass(0.02)
            XCTAssertEqual(try shade(drawer) / 0.32, Double(drawer.content.shownFrame.minX / 304 + 1), accuracy: 0.02)
        }
        drawer.removeImmediately()
    }

    func testDismissingTurnsBackFromWhereThePanelIs() throws {
        let drawer = try drawer()
        var dismissed = 0
        drawer.onDismiss = { dismissed += 1 }
        drawer.present(in: window.root)
        stage.draw(in: size, at: now)
        pass(0.04)
        let midway = drawer.content.shownFrame.minX, dim = try shade(drawer)
        XCTAssertTrue(midway > -304 && midway < 0)
        XCTAssertTrue(dim > 0 && dim < 0.32)
        drawer.dismiss()
        XCTAssertTrue(drawer.isClosing)
        XCTAssertEqual(drawer.content.shownFrame.minX, midway, accuracy: 0.01)
        XCTAssertEqual(try shade(drawer), dim, accuracy: 0.004)
        pass(0.1)
        XCTAssertLessThan(drawer.content.shownFrame.minX, midway)
        XCTAssertLessThan(try shade(drawer), dim)
        XCTAssertEqual(dismissed, 0)
        pass(0.15)
        XCTAssertNil(drawer.view.superview)
        XCTAssertEqual(dismissed, 1)
    }

    func testAPressOnTheShadeAndEscapeClose() throws {
        for key in [false, true] {
            let drawer = try drawer()
            var dismissed = 0, passed: [String] = []
            drawer.onDismiss = { dismissed += 1 }
            for (code, name): (UInt16, String) in [(0, "a"), (53, "escape")] {
                window.router.setKey(code, with: self, priority: .low) { _ in passed.append(name); return .invoked }
            }
            drawer.present(in: window.root)
            pass(0.21)
            press(CGPoint(x: 100, y: 200))
            XCTAssertFalse(drawer.isClosing)
            type("a")
            XCTAssertFalse(drawer.isClosing)
            if key { type("escape", isNamed: true) } else { press(CGPoint(x: 600, y: 200)) }
            XCTAssertEqual(passed, [])
            window.router.removeAll(of: self)
            XCTAssertTrue(drawer.isClosing)
            XCTAssertEqual(dismissed, 0)
            pass(0.25)
            XCTAssertEqual(dismissed, 1)
            XCTAssertNil(drawer.view.superview)
        }
    }

    func testADrawerOpenedAgainWhileItClosesStays() throws {
        let drawer = try drawer("easeOutCirc")
        var dismissed = 0
        drawer.onDismiss = { dismissed += 1 }
        drawer.present(in: window.root)
        pass(0.21)
        drawer.dismiss()
        pass(0.08)
        XCTAssertEqual(try shade(drawer), 0.32 * 0.6, accuracy: 0.02)
        drawer.present(in: window.root)
        XCTAssertFalse(drawer.isClosing)
        XCTAssertEqual(try shade(drawer), 0, accuracy: 0.004)
        XCTAssertEqual(drawer.content.shownFrame.minX, -304, accuracy: 0.01)
        pass(0.4)
        XCTAssertEqual(dismissed, 0)
        XCTAssertTrue(drawer.view.superview === window.root)
        XCTAssertEqual(try shade(drawer), 0.32, accuracy: 0.004)
        XCTAssertEqual(drawer.content.shownFrame, CGRect(x: 0, y: 0, width: 304, height: 500))
        drawer.removeImmediately()
    }
}
