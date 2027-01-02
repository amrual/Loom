import LoomCore
import XCTest

final class VectorStrokeTests: XCTestCase {
    func testNamesPickTheCapAndTheJoin() {
        XCTAssertEqual(["butt", "round", "square", "", "flat"].map { LoomStrokeCap(named: $0) }, [.butt, .round, .square, .butt, .butt])
        XCTAssertEqual(["miter", "round", "bevel", "", "sharp"].map { LoomStrokeJoin(named: $0) }, [.miter, .round, .bevel, .miter, .miter])
    }

    func testARevealTakesAsLongAsASlidingStrip() {
        XCTAssertEqual(LoomRevealMotion.duration, LoomSlideMotion.stripDuration)
        XCTAssertEqual(LoomRevealMotion.flashOpacity, 0.5)
    }
}
