@testable import LoomCore
@testable import LoomUI
import LoomCompiler
import XCTest

final class MenuSubtreeTests: XCTestCase {
    func testPointerInsetsSkipOuterEdgeForHighlight() throws {
        let item = LoomMenuEntry(title: "Item")
        let document = try LoomCompiler.compile(#"Rect().fillWidth().fillHeight().id("menu.0")"#)
        let app = LoomApplicationPage(id: "menu", document: document, context: .init(theme: .light, localize: { $0 }), initialState: [:], frame: CGRect(origin: .zero, size: CGSize(width: 50, height: 100)), trust: .app)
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
