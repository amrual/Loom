import LoomCoreAnimation
import XCTest

final class InactivePausePolicyTests: XCTestCase {
    func testRepeatsForever() {
        XCTAssertTrue(LoomInactivePausePolicy.repeatsForever(repeatCount: .infinity, repeatDuration: 0))
        XCTAssertTrue(LoomInactivePausePolicy.repeatsForever(repeatCount: 0, repeatDuration: .infinity))
        XCTAssertTrue(LoomInactivePausePolicy.repeatsForever(repeatCount: 1_000, repeatDuration: 0))
        XCTAssertFalse(LoomInactivePausePolicy.repeatsForever(repeatCount: 999, repeatDuration: 10))
    }

    func testSpeedAndBeginTime() {
        XCTAssertEqual(LoomInactivePausePolicy.restoredSpeed(nil), 1)
        XCTAssertEqual(LoomInactivePausePolicy.restoredSpeed(0), 1)
        XCTAssertEqual(LoomInactivePausePolicy.restoredSpeed(2.5), 2.5)

        XCTAssertEqual(LoomInactivePausePolicy.resumedBeginTime(now: 100, pausedOffset: 20, speed: 2), 90, accuracy: 1e-9)
    }
}
