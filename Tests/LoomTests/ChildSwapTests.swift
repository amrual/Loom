import CLoomBridge
import LoomCompiler
@testable import LoomCore
import XCTest

final class ChildSwapTests: XCTestCase {
    func testOnlyContainersThatNameATransitionAreFollowed() throws {
        let followed = "ZStack { Rect() }.contentTransition(\"fade\")", others = ["Text(\"a\").contentTransition(\"fade\")", "ScrollView { Rect() }.contentTransition(\"fade\")"]
        func count(_ views: [String]) throws -> Int { try LoomCompiler.compile("VStack { \(views.joined(separator: " ")) }").nodes(flagged: LOOM_NODE_SWAPS_CONTENT).count }
        XCTAssertEqual(try count([followed]), 1)
        XCTAssertEqual(try count([followed] + others), 1)
        for other in others { XCTAssertEqual(try count([other]), 0, other) }
    }
}
