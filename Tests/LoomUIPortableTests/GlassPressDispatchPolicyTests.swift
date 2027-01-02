import XCTest
@testable import LoomUI

final class GlassPressDispatchPolicyTests: XCTestCase {
    private typealias Press = GlassPressDispatchPolicy

    func testSpringPlaybackAndDirection() {
        XCTAssertEqual(Press.spring.mass, 5)
        XCTAssertEqual(Press.spring.stiffness, 900)
        XCTAssertEqual(Press.spring.damping, 88)
        for pressed in [false, true] {
            let playback = Press.playback(settlingDuration: 0.6, pressed: pressed)
            XCTAssertEqual(playback.speed, 2)
            XCTAssertEqual(playback.remove, !pressed)
        }
    }
}
