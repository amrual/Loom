import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class RowExitTests: XCTestCase {
    private func make(_ source: String) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        view.structuralAnimation = 0
        view.updateNow()
        view.structuralAnimation = 0.25
        return view
    }

    private func layer(_ id: String, in view: LoomView) throws -> LoomLayer {
        try XCTUnwrap(view.element(id: id)?.renderObject as? LoomLayer)
    }

    private func set(_ slot: String, _ value: Value, in view: LoomView, animated: Bool = true) {
        view.structuralAnimation = animated ? 0.25 : 0
        view.runtime.set(slot, value)
        view.updateNow()
    }

    private let rows = """
    component Mark(name) { Rect().fill("#00ff00").frame(width: 20, height: 20).transition("fade|fade/1.0").id(name) }
    state rows = [1, 2, 3]
    state marked = false
    ScrollView { List(spacing: 0) {
        for r in rows key r {
            VStack { Rect().fill("#0000ff").frame(width: 30, height: 30).id("plain\\(r)") if marked { Mark(name: "mark\\(r)") } }
        }
    } }
    """

    func testAnExitFromABranchThatOpenedLaterStillPlays() throws {
        let view = try make(rows)
        set("marked", .bool(true), in: view, animated: false)
        let mark = try layer("mark2", in: view)
        set("marked", .bool(false), in: view, animated: false)
        XCTAssertNotNil(mark.animation(forKey: "retire"))
        XCTAssertNotNil(mark.superlayer)
    }

    func testAnExitAComponentBringsIntoARowPlaysWhenTheRowLeaves() throws {
        let view = try make(rows)
        set("marked", .bool(true), in: view, animated: false)
        let mark = try layer("mark2", in: view), stays = try layer("mark1", in: view)
        set("rows", .list([.int(1), .int(3)]), in: view, animated: false)
        XCTAssertNotNil(mark.superlayer)
        XCTAssertNotNil(mark.animation(forKey: "retire"))
        XCTAssertNil(stays.animation(forKey: "retire"))
    }

    func testAMatchedViewInOneBranchOfARowHandsItsPlaceOver() throws {
        let view = try make("""
        state rows = [1, 2, 3]
        state open = 0
        ZStack(alignment: .topLeading) {
            ScrollView { List(spacing: 0) {
                for r in rows key r {
                    VStack { if r == 2 { if open != r { Rect().fill("#ff0000").frame(width: 40, height: 40).animation(duration: 0.3).matchedGeometry("m\\(r)").id("small") } } else { Rect().frame(width: 40, height: 40) } }
                }
            } }
            if open > 0 { Rect().fill("#ff0000").frame(width: 200, height: 200).matchedGeometry("m\\(open)").animation(duration: 0.3).id("big") }
        }
        """)
        let small = try layer("small", in: view)
        let start = small.convert(small.bounds, to: view.layer)
        set("open", .int(2), in: view)
        let big = try layer("big", in: view)
        let move = try XCTUnwrap(big.animation(forKey: "loom.matched.position") as? CABasicAnimation)
        let from = try XCTUnwrap((move.fromValue as? NSValue)?.pointValue)
        let host = try XCTUnwrap(big.superlayer)
        let expected = host.convert(CGPoint(x: start.midX, y: start.midY), from: view.layer)
        XCTAssertEqual(from.x, expected.x, accuracy: 0.5)
        XCTAssertEqual(from.y, expected.y, accuracy: 0.5)
    }

    func testAReloadedTemplateBringsItsOwnExits() throws {
        func source(_ transition: String) -> String {
            """
            state rows = [1, 2, 3]
            ScrollView { List(spacing: 0) {
                for r in rows key r { VStack { Rect().fill("#0000ff").frame(width: 30, height: 30).animation(duration: 0.3)\(transition).id("r\\(r)") } }
            } }
            """
        }
        let fading = #".transition("fade|fade/1.0")"#
        for (first, second, plays) in [("", fading, true), (fading, "", false)] {
            let view = try make(source(first))
            view.structuralAnimation = 0
            view.reload(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile(source(second)))
            view.updateNow()
            XCTAssertEqual(try XCTUnwrap(view.element(id: "r2")).traits.contains(.transition), plays)
            let leaving = try layer("r2", in: view)
            set("rows", .list([.int(1), .int(3)]), in: view, animated: false)
            XCTAssertEqual(leaving.animation(forKey: "retire") != nil && leaving.superlayer != nil, plays)
        }
    }

    func testAContainerTransitionAroundARowStillSwaps() throws {
        let view = try make("""
        state shown = 1
        VStack {
            VStack { for r in [shown] key r { VStack { Rect().fill("#0000ff").frame(width: 30, height: 30).id("r\\(r)") } } }
                .background("#ffffff").contentTransition("fade").id("host")
        }
        """)
        let host = try layer("host", in: view)
        XCTAssertNil(host.animation(forKey: kCATransition))
        set("shown", .int(2), in: view)
        XCTAssertNotNil(host.animation(forKey: kCATransition))
    }
}
