import AppKit
import CLoomMacDisplay
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class DirectChatSelectionTests: LoomUITestCase {
    override func tearDown() {
        LoomCaches.purge()
        super.tearDown()
    }

    @MainActor private func host(selecting: Bool = false, picked: [Value] = [], theme: LoomTheme = .light) throws -> LoomMacPageView {
        let document = try LoomCompiler.compile(Self.fixture("chat-text-selection"), trust: .app)
        let view = openPage(document: document, theme: theme, initialState: [
            "selecting": .bool(selecting),
            "picked": .list(picked)
        ], frame: CGRect(x: 0, y: 0, width: 960, height: 720), trust: .app, rendersInitially: false)
        view.text.sharedBoxes = nil
        return shown(view)
    }

    @MainActor private func textBoxes(_ view: LoomMacPageView) -> [String: String] {
        var out: [String: String] = [:]
        for e in view.elements(where: { $0.kind == .text }) {
            guard let layer = view.attachmentLayers(id: e.style.id).first else { continue }
            let box = view.text.box(e, maxWidth: layer.bounds.width)
            out[e.style.id] = "\(box.string) \(layer.bounds.size)"
        }
        XCTAssertFalse(out.isEmpty)
        return out
    }

    @MainActor private func paints(_ view: LoomMacPageView, _ ids: Dictionary<String, String>.Keys) -> [AnyObject] {
        ids.compactMap { view.attachmentLayer(id: $0) }.compactMap {
            ($0.contents ?? LoomMacKeptPaint($0) ?? ($0.sublayers?.first as? CATextLayer)) as AnyObject?
        }
    }

    @MainActor func testSelectingSlidesRowsWithoutRepaintingBubbleText() throws {
        for theme in [LoomTheme.light, LoomTheme.dark] {
            let view = try host(theme: theme)
            let beforeBoxes = textBoxes(view)
            let before = paints(view, beforeBoxes.keys)
            set(view, "selecting", .bool(true))
            let after = paints(view, beforeBoxes.keys)
            let deltaSkipped = after.filter { current in before.contains { current === $0 } }.count
            let deltaPainted = max(before.count, after.count) - deltaSkipped
            XCTAssertGreaterThan(deltaSkipped, 0)
            XCTAssertLessThan(deltaPainted, 40)
            XCTAssertEqual(textBoxes(view), beforeBoxes)
            let fresh = try host(selecting: true, theme: theme)
            XCTAssertEqual(try pixels(view), try pixels(fresh))
        }
    }

    @MainActor func testPickingARowPaintsChromeWithoutReshapingBubbleText() throws {
        let view = try host(selecting: true)
        let beforeBoxes = textBoxes(view)
        let before = view.text.layouts
        set(view, "picked", .list([.int(8)]))
        XCTAssertEqual(textBoxes(view), beforeBoxes)
        XCTAssertLessThan(view.text.layouts - before, 12)
        let fresh = try host(selecting: true, picked: [.int(8)])
        XCTAssertEqual(try pixels(view), try pixels(fresh))
        view.replaceTheme(.dark)
        view.updateNow()
        let dark = try host(selecting: true, picked: [.int(8)], theme: .dark)
        XCTAssertEqual(try pixels(view), try pixels(dark))
    }
}
