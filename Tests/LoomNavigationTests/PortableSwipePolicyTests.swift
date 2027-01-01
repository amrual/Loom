import Foundation
import struct LoomNavigation.LoomSwipeTracker
import protocol LoomNavigation.LoomHorizontalScrollConsumer
import XCTest

final class LoomPortableSwipePolicyTests: XCTestCase {
    func testHorizontalOwnershipReachesTheFirstActiveAncestor() {
        final class Node: LoomNavigation.LoomHorizontalScrollConsumer {
            var parent: Node?
            var active = false

            func consumesHorizontalScroll(atWindowPoint point: CGPoint) -> Bool {
                active && point.x > 0
            }
        }

        let hit = Node(), parent = Node()
        hit.parent = parent
        let point = CGPoint(x: 5, y: 1)
        XCTAssertFalse(LoomSwipeTracker.isConsumed(at: point, startingAt: hit, parent: \.parent))
        XCTAssertFalse(LoomSwipeTracker.isConsumed(at: .zero, startingAt: parent.parent, parent: \.parent))
        parent.active = true
        XCTAssertTrue(LoomSwipeTracker.isConsumed(at: point, startingAt: hit, parent: \.parent))
        XCTAssertTrue(LoomSwipeTracker.isConsumed(at: CGPoint(x: 1, y: 0), startingAt: hit, parent: \.parent))
        XCTAssertFalse(LoomSwipeTracker.isConsumed(at: .zero, startingAt: hit, parent: \.parent))
    }
}
