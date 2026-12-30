import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class ScrollPauseTests: XCTestCase {
    private final class Page {
        let session: LoomLayoutSession
        var scroll: Element { session.runtime.root }

        init(_ kind: String = "", content: Int = 300) throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile("""
            state length = \(content)
            ScrollView(\(kind)) { Rect().frame(width: length, height: length) }
            """), measurer: FixedTextMeasurer(), trust: .app, visibleRowsOnly: true)
            layout()
        }

        func layout() {
            _ = session.runtime.flush()
            session.engine.placePage(session.runtime, in: CGSize(width: 100, height: 100))
        }

        func resize(_ length: Int) {
            session.runtime.set("length", .int(length))
            layout()
        }
    }

    func testAScrollMovesInsideItsContent() throws {
        let page = try Page("anchor: .bottom"), scroll = page.scroll
        XCTAssertEqual(scroll.maxScrollOffset, 200)
        scroll.scrollOffset.y = 0
        for (step, moves, offset, bottom) in [(50, true, 50, false), (-80, true, 0, false), (-1, false, 0, false), (199.4, true, 199.4, false),
                                              (0.1, true, 199.5, true), (90, true, 200, true), (3, false, 200, true), (-0.6, true, 199.4, false)] as [(CGFloat, Bool, CGFloat, Bool)] {
            XCTAssertEqual(scroll.moveScroll(by: step), moves, "\(step)")
            XCTAssertEqual(scroll.scrollOffset.y, offset, accuracy: 1e-9, "\(step)")
            XCTAssertEqual(scroll.sticksToBottom, bottom, "\(step)")
        }
        page.resize(80)
        scroll.scrollOffset.y = 5
        XCTAssertTrue(scroll.moveScroll(by: 5))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testAScrollMayRestBeyondItsContent() throws {
        let scroll = try Page("anchor: .bottom").scroll
        for (offset, bottom) in [(-30, false), (120, false), (199.5, true), (260, true)] as [(CGFloat, Bool)] {
            scroll.settleScroll(at: offset)
            XCTAssertEqual(scroll.scrollOffset.y, offset)
            XCTAssertEqual(scroll.sticksToBottom, bottom, "\(offset)")
        }
    }

    func testAStripMovesInsideItsContent() throws {
        let page = try Page(".horizontal"), strip = page.scroll
        for (step, moves, offset) in [(50, true, 50), (-80, true, 0), (-1, false, 0), (500, true, 200), (1, false, 200)] as [(CGFloat, Bool, CGFloat)] {
            XCTAssertEqual(strip.moveScroll(by: step), moves, "\(step)")
            XCTAssertEqual(strip.scrollOffset, CGPoint(x: offset, y: 0), "\(step)")
        }
        page.resize(60)
        strip.scrollOffset.x = 5
        XCTAssertTrue(strip.moveScroll(by: 10))
        XCTAssertEqual(strip.scrollOffset.x, 0)
    }

    func testOnlyBranchesWithAScrollAreaAreSearched() throws {
        let page = try Page()
        let nodes = [Node(kind: .vstack, children: [1, 4]), Node(kind: .conditional, children: [2]), Node(kind: .group, children: [3]), Node(kind: .hscroll, children: [5]),
                     Node(kind: .hstack, children: [5, 5]), Node(kind: .text), Node(kind: .vstack, children: [99])]
        XCTAssertEqual(type(of: page.session.runtime).branches(nodes, holding: \.isScroll), [true, true, true, false, false, false, true])
    }

    func testTheScrollAreasOfAPageAreFoundWithoutItsOtherRows() throws {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        component Strip(n) { VStack { Text(n) if n % 2 == 0 { ScrollView(.horizontal) { Text(n) } } else { Text("none") } } }
        ScrollView { VStack { for i in range(6) key i { Strip(i) } for i in range(50) key i { HStack { Text(i) } } ScrollView { Text("last") } } }
        """), trust: .app)), found = runtime.scrollElements(andTokenFields: true)
        var all: [Int32: [ObjectIdentifier]] = [:]
        runtime.root.forEachInSubtree { if $0.kind.isScroll || $0.kind == .tokenField { all[$0.node, default: []].append(ObjectIdentifier($0)) } }
        XCTAssertGreaterThan(all.values.joined().count, 4)
        XCTAssertEqual(found.mapValues { $0.map(ObjectIdentifier.init) }, all)
    }
}
