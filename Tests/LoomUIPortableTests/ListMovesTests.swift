import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class ListMovesTests: XCTestCase {
    private final class Page {
        let session: LoomLayoutSession

        init() throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile("""
            state rows = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
            ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(width: 200, height: 20 + row) } }.padding(top: 15) }
            """), measurer: ZeroTextMeasurer(), trust: .app, visibleRowsOnly: true)
            layout()
            session.runtime.root.scrollOffset.y = 50
        }

        @discardableResult
        func layout() -> [LoomLazyRowMove] {
            let moves = session.runtime.flush().lazyRowMoves
            for list in session.runtime.lazyForEaches { for index in 0..<list.rowCount { session.runtime.realize(list, row: index) } }
            _ = session.runtime.flush()
            session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 100))
            return moves
        }

        func list() throws -> Element { try XCTUnwrap(session.runtime.lazyForEaches.first) }
    }

    func testAMoveReportsThePreviousIndexAndLooksUpTheNewOne() throws {
        let page = try Page(), list = try page.list()
        XCTAssertTrue(page.session.runtime.applyListOps("rows", [.move(key: .int(3), to: 8)]))
        let moves = page.layout()
        XCTAssertEqual(moves.map(\.key), [.int(3)])
        let move = try XCTUnwrap(moves.first)
        XCTAssertTrue(move.list === list)
        XCTAssertEqual(move.oldIndex, 2)
        let index = try XCTUnwrap(page.session.runtime.lazyIndex(of: .int(3), in: list, hint: nil))
        XCTAssertEqual(index, 8)
    }
}
