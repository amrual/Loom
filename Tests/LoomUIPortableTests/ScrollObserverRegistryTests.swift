import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class ScrollObserverRegistryTests: XCTestCase {
    func testAddAssignsMonotonicIDsAndPreservesStripsFlag() {
        var registry = LoomScrollObserverRegistry()

        let first = registry.add(strips: false) { _ in }
        let second = registry.add(strips: true) { _ in }

        XCTAssertEqual(first, 1)
        XCTAssertEqual(second, 2)
        XCTAssertEqual(registry.nextId, 2)
        XCTAssertEqual(registry.entries.count, 2)
        XCTAssertFalse(registry.entries[0].strips)
        XCTAssertTrue(registry.entries[1].strips)
    }

    func testRemoveDropsOnlyMatchingObserverAndHandlesMissingID() {
        var registry = LoomScrollObserverRegistry()

        let first = registry.add { _ in }
        let second = registry.add(strips: true) { _ in }
        let third = registry.add { _ in }

        registry.remove(999)
        XCTAssertEqual(registry.entries.map(\.id), [first, second, third])

        registry.remove(second)
        XCTAssertEqual(registry.entries.map(\.id), [first, third])

        registry.remove(first)
        registry.remove(third)
        XCTAssertTrue(registry.entries.isEmpty)
    }

    #if LOOM_PORTABLE
    func testOffsetObserversShareIDsAndDispatchSnapshots() throws {
        let view = LoomView(document: try LoomCompiler.compile("ScrollView { Rect() }"))
        let scroll = view.runtime.root!
        var events: [Int] = []
        var last = 0
        let first = view.addScrollObserver { _ in
            events.append(1)
            view.removeScrollObserver(last)
        }
        last = view.addScrollObserver { _ in events.append(3) }
        XCTAssertEqual([first, last], [1, 2])
        view.notifyScrollObservers(scroll)
        view.notifyScrollObservers(scroll)
        view.removeScrollObserver(first)
        view.notifyScrollObservers(scroll)
        XCTAssertEqual(events, [1, 3, 1])
    }
    #endif
}
