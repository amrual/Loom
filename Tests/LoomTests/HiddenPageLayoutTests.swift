import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class HiddenPageLayoutTests: XCTestCase {
    private struct Side {
        let session: LoomLayoutSession
        var engine: LoomHostLayout { session.engine }

        init(_ document: Document) {
            session = LoomLayoutSession(document: document, measurer: FixedMeasurer(), visibleRowsOnly: true)
            engine.holdsHiddenPages = true
        }

        func pager() -> Element? {
            func find(_ e: Element) -> Element? {
                if e.isPager { return e }
                for c in e.children { if let found = find(c) { return found } }
                return nil
            }
            return find(session.runtime.root)
        }

        func layout(_ size: CGSize) {
            _ = session.runtime.flush()
            engine.placePage(session.runtime, in: size)
            settle(session.runtime.root)
        }
    }

    private static let rows = """
    state page = 0
    state first = "short"
    state second = "short"
    Pager(selection: page) {
        ScrollView { VStack(spacing: 0) { HStack { Text(first) }; HStack { Text("below the first") } } }.id("one")
        ScrollView { VStack(spacing: 0) { HStack { Text(second) }; HStack { Text("below the second") } } }.id("two")
        ScrollView { VStack(spacing: 0) { HStack { Text(second) } } }.id("three")
    }
    """

    private let long = "one two three four five six seven eight nine ten eleven twelve"

    func testReplacingAPagedDocumentReleasesTheOldPager() throws {
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        let size = CGSize(width: 320, height: 480)
        weak var pager: Element?
        try autoreleasepool {
            let original = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(Self.rows), trust: .untrusted))
            engine.holdsHiddenPages = true
            engine.placePage(original, in: size)
            XCTAssertTrue(original.root.isPager)
            pager = original.root
        }
        let replacement = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(#"Text("replacement")"#), trust: .untrusted))
        engine.holdsHiddenPages = false
        engine.placePage(replacement, in: size)
        withExtendedLifetime(engine) { XCTAssertNil(pager) }
    }

    func testRemovedRowsDoNotStayHeld() throws {
        let side = Side(try LoomCompiler.compile("""
        state page = 0
        state shown = true
        state label = "short"
        Pager(selection: page) {
            Text("one")
            VStack(spacing: 0) { if shown { HStack { Text(label) } }; Text("end") }
        }
        """))
        let size = CGSize(width: 120, height: 200)
        side.layout(size)
        weak var row: Element?
        try autoreleasepool {
            let page = try XCTUnwrap(side.pager()).layoutChildren[1]
            row = page.layoutChildren[0]
            side.session.runtime.set("label", .string(long))
            side.layout(size)
        }
        side.session.runtime.set("shown", .bool(false))
        side.layout(size)
        side.session.runtime.set("page", .int(1))
        side.layout(size)
        XCTAssertNil(row)
        XCTAssertEqual(try XCTUnwrap(side.pager()).layoutChildren[1].layoutChildren.count, 1)
    }
}
