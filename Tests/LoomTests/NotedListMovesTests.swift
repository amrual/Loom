import LoomCompiler
@testable import LoomCore
import XCTest

final class NotedListMovesTests: XCTestCase {
    private final class Page {
        let session: LoomLayoutSession
        private(set) lazy var runtime = session.runtime

        init(axis: String = "", list: String = "List", offset: CGFloat = 0) throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile("""
            state rows = range(0, 60)
            ScrollView\(axis) { \(list)(spacing: 0) { for row in rows key row { Rect().frame(width: 20, height: 20) } } }
            """), measurer: FixedMeasurer(), visibleRowsOnly: true)
            layout()
            guard offset > 0 else { return }
            runtime.root.scrollOffset.y = offset
            layout()
        }

        func layout() { _ = session.layout(in: CGSize(width: 100, height: 100)) }

        func row(_ key: Int) -> Element? { runtime.lazyForEaches.first?.children.first { runtime.rowKey(of: $0) == .int(key) } }

        func move(_ key: Int, to index: Int) {
            XCTAssertTrue(runtime.applyListOps("rows", [.move(key: .int(key), to: index)]))
            runtime.animateNextFlush(0.4)
            layout()
        }
    }

    func testMovingARowAboveTheViewportKeepsTheScrollAnchored() throws {
        let page = try Page(offset: 200)
        page.move(12, to: 2)
        XCTAssertEqual(page.runtime.root.scrollOffset.y, 220)
    }

    func testMovingAnOffscreenRowIntoViewKeepsItRealized() throws {
        let page = try Page()
        XCTAssertNotNil(page.row(5))
        page.move(5, to: 1)
        XCTAssertNotNil(page.row(5))
    }
}
