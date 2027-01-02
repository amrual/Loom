import LoomCompiler
import LoomCore
@testable import LoomDesktop
import LoomNavigation
@testable import LoomRenderer
@testable import LoomUI
import XCTest

class HostedScrollTestCase: DesktopStageTestCase {
    let size = CGSize(width: 240, height: 120)
    let point = CGPoint(x: 180, y: 50)

    override func setUp() {
        super.setUp()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(Screen.rollsWheel, false) { Screen.rollsWheel = $0 }
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
    }

    func turn(_ screen: Screen, _ dy: Double, phase: Int = 0, momentum: Int = 0) {
        let wheel: [Value] = [.int(3), .double(180), .double(50), .double(0), .double(dy), .int(phase), .int(momentum), .bool(true), .int(0), .bool(true)]
        _ = screen.hostedPage?.send([[.int(9), .bool(false), .bool(false)], [.int(24), .bool(false)], [.int(23), .bool(true)], wheel], at: point, modifiers: 0)
    }

    func readScroll<T>(_ source: String, update: Bool, _ read: (LoomView, Screen) throws -> T) throws -> T {
        let window = LoomViewWindow(size: size)
        let view = LoomView(document: try LoomCompiler.compile(source), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.clock.uptime = { 0 }
        if update { view.updateNow() }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertTrue(screen.drawsRustPage, screen.fallbackReason ?? "")
        let result = try withExtendedLifetime(window) { try read(view, screen) }
        XCTAssertTrue(screen.drawsRustPage, screen.fallbackReason ?? "")
        return result
    }
}

final class RustHostedScrollOffsetTests: HostedScrollTestCase {
    override func setUp() {
        super.setUp()
        hold(LoomPortableInput.shared.reducesMotion, false) { LoomPortableInput.shared.reducesMotion = $0 }
    }

    private struct Offset: Equatable {
        let resting: CGFloat
        let shown: CGPoint

        init(_ view: LoomView, _ element: Element) {
            resting = view.restingScrollOffset(of: element)
            shown = view.visualScrollOffset(of: element)
        }

        init(_ y: CGFloat, x: CGFloat = 0, to: CGFloat? = nil) {
            resting = to ?? y
            shown = CGPoint(x: x, y: y)
        }
    }

    func testTheAppReadsTheRightListBetweenWheelEventsAndDuringMomentum() throws {
        let offsets: [Offset] = try readScroll("""
        HStack(spacing: 0) {
            for i in [7, 42] key i {
                ScrollView { Rect().frame(width: 120, height: 600) }.frame(width: 120, height: 120).id("list" + str(i))
            }
        }
        """, update: true) { view, screen in
            let left = try XCTUnwrap(view.scrollElement(id: "list7")), right = try XCTUnwrap(view.scrollElement(id: "list42"))
            turn(screen, -25)
            let model = right.scrollOffset
            var result = [Offset(view, left), Offset(view, right)]
            XCTAssertEqual(right.scrollOffset, model)
            turn(screen, -10)
            result.append(Offset(view, right))
            turn(screen, 0, phase: 8)
            turn(screen, -15, momentum: 4)
            result += [Offset(view, right), Offset(view, left)]
            view.scroll(right, toOffset: 90, animated: false)
            result.append(Offset(view, right))
            view.scroll(right, toOffset: 130, animated: true)
            result.append(Offset(view, right))
            return result
        }
        XCTAssertEqual(offsets, [Offset(0), Offset(25), Offset(35), Offset(50), Offset(0), Offset(90), Offset(90, to: 130)])
    }
}
