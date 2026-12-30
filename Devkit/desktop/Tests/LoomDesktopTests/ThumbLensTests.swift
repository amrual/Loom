@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class ThumbLensTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 400, height: 70) }
    private let slider = #"StepSlider(value: step, steps: ["1h", "1d", "1w", "Never"]).padding(h: 14, v: 12).fillWidth().onChange { step = newValue }"#
    private let toggle = "ZStack { Toggle(isOn: $on).frame(width: 44, height: 24) }.fillWidth().fillHeight()"
    private var programs = 0

    override func setUp() {
        GlassSetting.requested = .gpui
        GlassSetting.supported = { true }
    }

    override func tearDown() {
        GlassSetting.requested = nil
        LoomStandardLibrary.reduceMotionOverride = nil
    }

    private func open(_ control: String) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile("state step = 0\nstate on = false\n\(control)"), title: "", size: size, state: [:])
        screen.clock.uptime = { 0 }
        screen.painter.glass.keyWindow = { true }
        screen.painter.glass.send = { [unowned self] in
            programs += $0.isEmpty ? 0 : 1
            return true
        }
        draw(screen, at: 0)
        return screen
    }

    private func draw(_ screen: Screen, at time: Double) { screen.frame(size, scale: 1, time: time) }

    private func find(_ kind: NodeKind, in screen: Screen) throws -> Element {
        func search(_ e: Element) -> Element? { e.kind == kind ? e : e.children.lazy.compactMap(search).first }
        return try XCTUnwrap(search(screen.runtime.root))
    }

    private func press(_ screen: Screen, _ x: CGFloat, y: CGFloat = 47) { screen.down(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: 0) }

    private func release(_ screen: Screen, _ x: CGFloat, y: CGFloat = 47) { screen.up(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: 0) }

    private func red(_ screen: Screen, _ point: CGPoint, at time: Double) throws -> Double {
        PressFades.areInstant = false
        let picture = try paintedData(size) { [self] _ in draw(screen, at: time) }
        return Double(try XCTUnwrap(TestPNG.decode(picture)).rgb(Int(point.x), Int(point.y)).r)
    }

    private func thumbPoint(_ control: String, in screen: Screen) throws -> CGPoint {
        let element = try find(control == slider ? .stepSlider : .toggle, in: screen)
        let rest = control == slider ? screen.painter.track(element).stepRects[0] : CGRect(x: 2, y: 4, width: 26, height: 16)
        return screen.layer(element).apply(CGPoint(x: rest.midX, y: rest.midY))
    }

    func testTheLensLiesOverTheThumbOfAStepSliderAndUnderThatOfASwitch() throws {
        for (control, shown) in [(slider, 0), (toggle, 127.5)] {
            let screen = try open(control), point = try thumbPoint(control, in: screen)
            screen.painter.glass.send = { [size] _ in
                Canvas().fill(CGRect(origin: .zero, size: size), Radii(0), Ink(0, 0, 0))
                return true
            }
            press(screen, point.x, y: point.y)
            _ = try red(screen, point, at: 0)
            XCTAssertEqual(try red(screen, point, at: 0.1), shown, accuracy: 3, control)
            screen.painter.glass.send = { _ in false }
            XCTAssertEqual(try red(screen, point, at: 0.1), 255, control)
        }
    }

    func testTheThumbIsDrawnWithItsFade() throws {
        for (control, opacity, shadow) in [(slider, 0.3154, 0), (toggle, 0.5, 0.12)] {
            let screen = try open(control), point = try thumbPoint(control, in: screen)
            XCTAssertEqual(try red(screen, point, at: 0), 255)
            press(screen, point.x, y: point.y)
            XCTAssertEqual(try red(screen, point, at: 0), 255)
            let half = try red(screen, point, at: 0.1), bare = try red(screen, point, at: 2), below = bare * (1 - shadow * opacity)
            XCTAssertLessThan(bare, 230, control)
            XCTAssertEqual(half, below + (255 - below) * opacity, accuracy: 3, control)
        }
    }

    func testLessMotionShowsNoLens() throws {
        LoomStandardLibrary.reduceMotionOverride = true
        for (control, x, y) in [(slider, 200, 47), (toggle, 190, 35)] as [(String, CGFloat, CGFloat)] {
            let screen = try open(control)
            press(screen, x, y: y)
            draw(screen, at: 0.1)
            screen.move(CGPoint(x: x + 20, y: y), held: true)
            draw(screen, at: 0.2)
            XCTAssertEqual(programs, 0, control)
            release(screen, x + 20, y: y)
            draw(screen, at: 0.3)
            XCTAssertEqual(programs, 0, control)
        }
    }
}
