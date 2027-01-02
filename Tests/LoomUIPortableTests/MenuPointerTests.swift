import CLoomBridge
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class MenuPointerTests: XCTestCase {
    #if LOOM_PORTABLE
    func testRowsMatchIndividualLookupInEntryOrder() throws {
        let view = LoomView(document: try LoomCompiler.compile("""
        ZStack(alignment: .topLeading) {
            VStack { Rect().frame(width: 15, height: 15).offset(x: 24, y: 8).id("menu.2") }
            Rect().frame(width: 15, height: 15).offset(x: 0, y: 12).id("menu.2")
            Rect().frame(width: 15, height: 15).offset(x: 6, y: 12).id("menu.3")
            Rect().frame(width: 22, height: 15).offset(x: 11, y: 9).id("menu.1")
            Rect().frame(width: 20, height: 12).id("menu.0")
            Rect().frame(width: 12, height: 5).offset(x: 38, y: 3).id("menu.4")
            Rect().frame(width: 12, height: 12).offset(x: 38, y: 12).id("menu.05")
        }.fillWidth().fillHeight()
        """), frame: CGRect(x: 0, y: 0, width: 60, height: 40), trust: .app)
        view.updateNow()
        var inert = LoomMenuEntry(title: "Inert")
        inert.inert = true
        let entries = [LoomMenuEntry(title: "Root"), .init(title: "Disabled", enabled: false), .init(title: "First"),
                       inert, .init(title: "", separator: true), .init(title: "Missing")]
        let presenter = LoomMenuPresenter(entries: entries, style: .init(backdrop: .veil, dark: false, fill: .white)) { _ in view }
        _ = presenter.hand(entries, at: 0, parentRow: nil)
        let rows = entries.indices.map { view.element(id: "menu.\($0)").map { view.rect(of: $0) } }
        XCTAssertEqual(rows, [
            CGRect(x: 0, y: 0, width: 20, height: 12),
            CGRect(x: 11, y: 9, width: 22, height: 15),
            CGRect(x: 24, y: 8, width: 15, height: 15),
            CGRect(x: 6, y: 12, width: 15, height: 15),
            CGRect(x: 38, y: 3, width: 12, height: 5),
            nil
        ])
        for y in 0...28 {
            for x in 0...50 {
                let point = CGPoint(x: x, y: y)
                let hit = presenter.pointerRows(in: view, level: 0, at: point, includingHighlight: true)
                let hoverOnly = presenter.pointerRows(in: view, level: 0, at: point, includingHighlight: false)
                XCTAssertEqual(hit.hovered, entries.indices.first { entries[$0].selectable && rows[$0]?.contains(point) == true })
                XCTAssertEqual(hit.highlighted, entries.indices.first { entries[$0].selectable && rows[$0]?.insetBy(dx: 5, dy: 1).contains(point) == true })
                XCTAssertEqual(hoverOnly.hovered, hit.hovered)
                XCTAssertNil(hoverOnly.highlighted)
            }
        }
    }

    func testRowsFollowChangingFitAlternative() throws {
        let view = LoomView(document: try LoomCompiler.compile("""
        ViewThatFits {
            VStack { Rect().frame(width: 20, height: 20).offset(x: 30, y: 0).id("menu.0") }.frame(width: 50, height: 20, alignment: .topLeading)
            VStack { Rect().frame(width: 20, height: 20).id("menu.0") }
        }
        """), frame: CGRect(x: 0, y: 0, width: 50, height: 20), trust: .app)
        let entries = [LoomMenuEntry(title: "Item")]
        let presenter = LoomMenuPresenter(entries: entries, style: .init(backdrop: .veil, dark: false, fill: .white)) { _ in view }
        _ = presenter.hand(entries, at: 0, parentRow: nil)
        let point = CGPoint(x: 10, y: 10)
        func hit(width: CGFloat) -> Int? {
            view.frame.size.width = width
            view.updateNow()
            return presenter.pointerRows(in: view, level: 0, at: point, includingHighlight: false).hovered
        }
        XCTAssertEqual(view.runtime.root.kind, .fits)
        XCTAssertNil(hit(width: 50))
        XCTAssertEqual(hit(width: 20), 0)
        XCTAssertNil(hit(width: 50))
    }
    #endif

    private func openingRelease(opened: Int?, covered: Bool = true, path: [Int?]) throws -> Bool {
        let document = try LoomCompiler.compile(#"VStack(spacing: 0) { for i in [0, 1, 2] { Rect().frame(width: 40, height: 20).id("menu.\(i)") } }"#)
        let app = LoomApplicationPage(id: "menu", document: document, context: .init(theme: .light, localize: { $0 }), initialState: [:], frame: CGRect(x: 0, y: 0, width: 40, height: 60), trust: .app)
        let view = try XCTUnwrap(app.platformView)
        view.updateNow()
        let entries = (0 ..< 3).map { LoomMenuEntry(title: String($0)) }
        let presenter = LoomMenuPresenter(entries: entries, style: .init(backdrop: .veil, dark: false, fill: LoomTheme.rgb(0))) { _ in view }
        _ = presenter.hand(entries, at: 0, parentRow: nil)
        func point(_ i: Int?) -> CGPoint { CGPoint(x: 10, y: (i ?? -1) * 20 + 10) }
        _ = presenter.pointerRows(in: view, level: 0, at: point(opened), event: LoomMenuEventPress, covered: covered)
        return path.reduce(false) { _, row in presenter.pointerRows(in: view, level: 0, at: point(row), event: LoomMenuEventDrag).hovered != nil }
    }

    func testAMenuOverItsButtonPicksOnlyAfterTheRowUnderThePointerWasLeft() throws {
        XCTAssertFalse(try openingRelease(opened: 0, path: [0, 0]))
        XCTAssertFalse(try openingRelease(opened: 0, path: [nil]))
        XCTAssertTrue(try openingRelease(opened: 0, path: [1, 2]))
        XCTAssertTrue(try openingRelease(opened: 0, path: [nil, 0]))
    }

    func testAMenuBelowItsButtonPicksTheRowOnRelease() throws {
        XCTAssertTrue(try openingRelease(opened: nil, covered: false, path: [2]))
        XCTAssertFalse(try openingRelease(opened: nil, covered: false, path: [nil]))
    }

    func testAPressOnThePaddingTakesTheFirstRowReachedForTheOneUnderIt() throws {
        XCTAssertFalse(try openingRelease(opened: nil, path: [nil, 0, 0]))
        XCTAssertTrue(try openingRelease(opened: nil, path: [0, 2]))
        XCTAssertTrue(try openingRelease(opened: nil, path: [0, 2, 0]))
    }

    func testOpeningPressUsesOnlyTheFrontmostContainingLevel() throws {
        var checkedLevels: [Int] = []
        var checkedRows: [Int] = []
        func target(dragged: Bool, frontRow: Int?) -> (Int, Int)? {
            LoomMenuPointer.openingPressTarget(dragged: dragged, levels: [0, 1, 2], contains: { level in
                checkedLevels.append(level)
                return level != 2
            }, row: { level in
                checkedRows.append(level)
                return level == 1 ? frontRow : 4
            })
        }
        XCTAssertNil(target(dragged: false, frontRow: 3))
        XCTAssertTrue(checkedLevels.isEmpty)
        XCTAssertTrue(checkedRows.isEmpty)
        XCTAssertNil(target(dragged: true, frontRow: nil))
        XCTAssertEqual(checkedLevels, [2, 1])
        XCTAssertEqual(checkedRows, [1])
        let (level, row) = try XCTUnwrap(target(dragged: true, frontRow: 3))
        XCTAssertEqual(level, 1)
        XCTAssertEqual(row, 3)
        XCTAssertNil(LoomMenuPointer.openingPressTarget(dragged: true, levels: [0, 1], contains: { _ in false }, row: { _ in
            XCTFail("Row lookup ran outside every menu level")
            return nil
        }))
    }
}
