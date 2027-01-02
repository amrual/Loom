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
    func testLiveAndOffsetObserversShareIDsAndDispatchSnapshots() throws {
        let view = LoomView(document: try LoomCompiler.compile("ScrollView { Rect() }"))
        let scroll = view.runtime.root!
        var events: [Int] = []
        var last = 0
        let first = view.addScrollObserver { _ in
            events.append(1)
            view.removeScrollObserver(last)
        }
        let live = view.addLiveScrollObserver { _, started in events.append(started ? 2 : -2) }
        last = view.addScrollObserver { _ in events.append(3) }
        XCTAssertEqual([first, live, last], [1, 2, 3])
        view.notifyGestureObservers(scroll, started: true, gesture: false)
        view.notifyGestureObservers(scroll, started: true, gesture: true)
        view.notifyScrollObservers(scroll)
        view.notifyScrollObservers(scroll)
        view.notifyGestureObservers(scroll, started: false, gesture: true)
        view.removeLiveScrollObserver(live)
        view.removeScrollObserver(first)
        view.notifyGestureObservers(scroll, started: true, gesture: true)
        XCTAssertEqual(events, [2, 1, 3, 1, -2])
    }
    #endif
}
