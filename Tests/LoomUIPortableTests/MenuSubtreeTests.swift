import CLoomBridge
import LoomGeometry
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
        let limits = [item, uncapped].compactMap { $0.menuHeightLimit.map(Double.init) }
        let sizing = loom_menu_place(LoomMenuPlace(natural), 100, 120, 400, 300, false, limits, limits.count)
        XCTAssertTrue(sizing.scrolls)
        XCTAssertEqual(CGSize(width: sizing.width, height: sizing.height), CGSize(width: 100, height: 80))
        XCTAssertEqual(sizing.frame.tokenRect.size, CGSize(width: 140, height: 120))
        let wide = LoomMenuPlace(CGSize(width: 500, height: 40))
        XCTAssertEqual(loom_menu_place(wide, 100, 600, 350, 900, false, nil, 0).width, 150)
        for width in [Double.infinity, 0] {
            XCTAssertEqual(loom_menu_place(wide, 100, 600, width, 900, false, nil, 0).width, 500)
        }
        let document = try LoomCompiler.compile(#"Rect().fillWidth().fillHeight().id("menu.0")"#)
        let app = LoomApplicationPage(id: "menu", document: document, context: .init(theme: .light, localize: { $0 }), initialState: [:], frame: CGRect(origin: .zero, size: natural), trust: .app)
        let view = try XCTUnwrap(app.platformView)
        view.updateNow()
        let presenter = LoomMenuPresenter(entries: [item], style: .init(backdrop: .veil, dark: false, fill: LoomTheme.rgb(0))) { _ in view }
        _ = presenter.hand([item], at: 0, parentRow: nil)
        let rows = presenter.pointerRows(in: view, level: 0, at: CGPoint(x: 4, y: 10), includingHighlight: true)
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
