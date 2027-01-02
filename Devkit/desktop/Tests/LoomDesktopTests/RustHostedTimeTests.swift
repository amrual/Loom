#if DEBUG && (os(Linux) || os(Windows))
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class RustHostedTimeTests: DesktopTextTestCase {
    private let window = TestRenderWindow()
    private let shrinks = CGPoint(x: 20, y: 60)
    private let page = """
    VStack(spacing: 0) {
        Rect().fill(.red).frame(width: 200, height: 40).onTap {}
        Rect().fill(.blue).frame(width: 200, height: 40).pressScale(0.5).pressOpacity(1).onTap {}
        Spacer()
    }.fillWidth().fillHeight()
    """

    private func draw(_ steps: [(time: Double, act: (Screen) -> Void)]) throws {
        let screen = try make(page)
        screen.clock.uptime = { [unowned self] in time }
        _ = try captureData(size, frame: { [unowned self] scale in
            window.perform { screen.frame(size, scale: scale, time: time) }
            XCTAssertTrue(screen.drawsRustPage)
        }) { [unowned self] index in
            guard index < steps.count else { return false }
            window.perform { steps[index].act(screen) }
            time = steps[index].time
            return true
        }
    }

    private func press(_ p: CGPoint, at now: Double) -> (Screen) -> Void { { [unowned self] in time = now; $0.pagePress(0, p) } }

    private func lift(_ p: CGPoint, at now: Double) -> (Screen) -> Void { { [unowned self] in time = now; $0.pagePress(1, p) } }

    func testInputsKeepTheirOrderAndNeverComeBeforeTheLastPicture() throws {
        var times: [Double] = []
        let note: (Screen) -> Void = { times.append($0.hostedPage?.now ?? -1) }
        try draw([(1, { _ in }), (1.05, { [unowned self] in
            note($0)
            press(shrinks, at: 1)($0)
            note($0)
            time = 1.02
            $0.hostedPointer([[.int(6), .double(shrinks.x), .double(shrinks.y), .double(Double($0.dragThreshold))]], at: shrinks, modifiers: 0)
            note($0)
            lift(shrinks, at: 1.04)($0)
            note($0)
        }), (1.1, note)])
        XCTAssertEqual(times, [1, 1, 1.02, 1.04, 1.05])
    }
}
#endif
