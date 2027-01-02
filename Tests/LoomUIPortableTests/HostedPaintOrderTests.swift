import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class HostedPaintOrderTests: XCTestCase {
    private final class View {}

    #if LOOM_PORTABLE
    func testMountedViewsFollowThePagesOrderAcrossAnInsertion() throws {
        let document = try LoomCompiler.compile("""
        meta nativesFollowPaintOrder = true
        state order = ["one", "two"]
        ZStack {
            for name in order key name { Media(name).id(name).frame(width: 30, height: 30) }
            Media("top").id("top").frame(width: 30, height: 30).zIndex(2)
        }
        """)
        let view = LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }),
                            frame: CGRect(x: 0, y: 0, width: 120, height: 60), media: { _, _ in LoomHostedControl(LoomHostView()) }, trust: .app)
        func check(_ names: [String]) throws {
            view.updateNow()
            let expected = try names.map { ObjectIdentifier(try XCTUnwrap(view.nativeView(id: $0))) }
            XCTAssertEqual(view.subviews.map(ObjectIdentifier.init).filter(expected.contains), expected)
        }
        try check(["one", "two", "top"])
        view.set("order", .list([.string("two"), .string("new"), .string("one")]))
        try check(["two", "new", "one", "top"])
    }
    #endif

    func testOnlyHostedViewsChangePlaces() throws {
        let views = (0..<5).map { _ in View() }
        func order(_ ranks: [(rank: Int, view: Int)]) -> [Int]? {
            HostedPaintOrder.restacked(views, hosted: ranks.map { ($0.rank, views[$0.view]) })?.compactMap { v in views.firstIndex { $0 === v } }
        }
        XCTAssertEqual(order([(9, 0), (2, 4), (5, 2)]), [4, 1, 2, 3, 0])
        XCTAssertNil(order([(9, 4), (2, 0), (5, 2)]), "already in order")
        XCTAssertNil(order([(1, 3)]))
        XCTAssertNil(order([]))
    }
}
