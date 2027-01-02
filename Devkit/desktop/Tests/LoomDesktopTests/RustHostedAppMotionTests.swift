#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import XCTest

final class RustHostedAppMotionTests: XCTestCase {
    private typealias Act = (Screen) -> Void
    private let size = CGSize(width: 240, height: 120)

    private func shown(_ views: String, _ acts: [Act] = []) throws -> [UInt8] {
        let screen = try Screen(document: LoomCompiler.compile("""
        state on = false
        on turn() { withAnimation(0.4) { on = !on } }
        ZStack(alignment: .topLeading) { \(views) }.fillWidth().fillHeight().background("#ffffff")
        """), title: "", size: size, state: [:])
        screen.clock.uptime = { 0 }
        var time = 1.0
        let picture = try captureData(size, 1, frame: { screen.frame(self.size, scale: $0, time: time) }, step: { at in
            XCTAssertTrue(screen.drawsRustPage)
            guard at < acts.count else { return false }
            time += 0.1
            acts[at](screen)
            return true
        })
        return try capturedPixels(picture, byteCount: Int(size.width * size.height) * 4) { read in
            _ = try paintedData(CGSize(width: 10, height: 10)) { _ in read() }
        }
    }

    func testReleasingAViewThatIsNotHeldLeavesTheHeldOnePressed() throws {
        let square = ##"Rect().fill("#c02020").frame(width: 40, height: 40)"##, other = "\n" + square + ".pressScale(0.8).offset(y: 60).id(\"other\")"
        let waits = Array(repeating: { (_: Screen) in }, count: 8)
        func row(_ act: @escaping (Screen, Element) -> Void) -> Act { { screen in
            screen.wakeForReading()
            screen.element(withId: "row").map { act(screen, $0) }
        } }
        let acts: [Act] = [row { $0.press($1, true) }, { screen in screen.element(withId: "other").map { screen.press($0, false) } }] + waits
        XCTAssertEqual(try shown(square + ".pressScale(0.8).id(\"row\")" + other, acts), try shown(square + ".scale(0.8)" + other))
    }
}
#endif
