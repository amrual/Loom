import XCTest
import LoomCore
@testable import LoomUI

final class GlassLayerPlanTests: XCTestCase {
    func testOnlyPinnedInstancesAreRemovedWithoutReorderingTheirSiblings() {
        final class Layer {}
        let a = Layer(), b = Layer(), c = Layer()
        var pins = LoomPinnedLayers()
        let layers = [a, b, a, c, b]
        pins.insert(ObjectIdentifier(b))
        XCTAssertTrue(pins.contains(b))
        XCTAssertFalse(pins.contains(c))
        XCTAssertEqual(pins.unpinned(layers)?.map(ObjectIdentifier.init), [a, a, c].map(ObjectIdentifier.init))
        XCTAssertEqual(pins.unpinned([b])?.count, 0)
        XCTAssertNil(pins.unpinned(nil as [Layer]?))
        pins.remove(ObjectIdentifier(b))
        XCTAssertEqual(pins.unpinned(layers)?.count, layers.count)
    }
}
