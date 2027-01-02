@testable import LoomCore
@testable import LoomUI
import LoomCompiler
import XCTest

final class MenuSubtreeTests: XCTestCase {
    func testSizingAndPointerInsets() throws {
        var item = LoomMenuEntry(title: "Item")
        item.menuHeightLimit = 80
        var uncapped = item
        uncapped.menuHeightLimit = 0
        let natural = CGSize(width: 50, height: 100)
        let sizing = LoomMenuSizing(natural: natural, minWidth: 100, maxHeight: 120, screenHeight: 300, screenWidth: 400, entries: [item, uncapped])
        XCTAssertTrue(sizing.scrolls)
        XCTAssertEqual(sizing.size, CGSize(width: 100, height: 80))
        let wide = LoomMenuSizing(natural: CGSize(width: 500, height: 40), minWidth: 100, maxHeight: 600, screenHeight: 900, screenWidth: 350, entries: [])
        XCTAssertEqual(wide.size.width, 150)
        let unbounded = LoomMenuSizing(natural: CGSize(width: 500, height: 40), minWidth: 100, maxHeight: 600, screenHeight: 900, screenWidth: .infinity, entries: [])
        XCTAssertEqual(unbounded.size.width, 500)
        XCTAssertNil(LoomMenuSizing.widthLimit(screenWidth: .infinity, minWidth: 100))
        XCTAssertNil(LoomMenuSizing.widthLimit(screenWidth: 0, minWidth: 100))
        XCTAssertEqual(LoomMenuSizing.widthLimit(screenWidth: 350, minWidth: 100), 150)
        let document = try LoomCompiler.compile(#"Rect().fillWidth().fillHeight().id("menu.0")"#)
        let app = LoomApplicationPage(id: "menu", document: document, context: .init(theme: .light, localize: { $0 }), initialState: [:], frame: CGRect(origin: .zero, size: natural), trust: .app)
        let view = try XCTUnwrap(app.platformView)
        view.updateNow()
        let rows = LoomMenuPresenter.pointerRows(in: view, entries: [item], at: CGPoint(x: 4, y: 10), includingHighlight: true)
        XCTAssertEqual(rows.hovered, 0)
        XCTAssertNil(rows.highlighted)
    }

    func testSubmenuRowsAreReplacedBySource() {
        let source = NSObject()
        let leaf = LoomMenuEntry(title: "Leaf", hovers: true, source: source)
        var tree = [LoomMenuEntry(title: "Branch", submenu: [leaf])]
        XCTAssertTrue(LoomMenuSubtree.replaceSubmenu(&tree, source: source, with: [leaf]))
        XCTAssertEqual(tree[0].submenu.first?.submenu.map(\.title), ["Leaf"])
    }
}
