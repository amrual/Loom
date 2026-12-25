#if LOOM_PORTABLE
import Foundation
import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableLayerOwnersTests: XCTestCase {
    private let window = LoomViewWindow(size: CGSize(width: 300, height: 300))

    func testAReplacementTakesThePlaceOfTheOldLayer() throws {
        let parent = SimpleLayer(), layers = (0 ..< 3).map { _ in SimpleLayer() }, next = SimpleLayer(), elsewhere = SimpleLayer()
        var log: [String] = []
        layers.forEach(parent.addSublayer)
        elsewhere.addSublayer(next)
        window.root.addSubview(LoomLayerView(parent))
        layers[1].didExitHierarchy = { log.append("out") }
        next.didEnterHierarchy = { log.append("in") }
        parent.replaceSublayer(layers[1], with: next)
        XCTAssertEqual(parent.sublayers?.map(ObjectIdentifier.init), [layers[0], next, layers[2]].map(ObjectIdentifier.init))
        XCTAssertEqual(log.sorted(), ["in", "out"])
        XCTAssertNil(layers[1].superlayer)
        XCTAssertEqual(elsewhere.sublayers?.count, 0)
        parent.replaceSublayer(layers[2], with: layers[0])
        XCTAssertEqual(parent.sublayers?.map(ObjectIdentifier.init), [next, layers[0]].map(ObjectIdentifier.init))
        parent.replaceSublayer(layers[1], with: SimpleLayer())
        next.replaceSublayer(layers[0], with: SimpleLayer())
        XCTAssertEqual(parent.sublayers?.count, 2, "a layer that isn't there is not replaced")
        let inner = SimpleLayer()
        next.addSublayer(inner)
        next.replaceSublayer(inner, with: parent)
        XCTAssertTrue(inner.superlayer === next, "a layer can't go into itself")
    }
}
#endif
