import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class MediaFollowsScrollTests: LoomUITestCase {
    private func makeView() throws -> LoomMacPageView {
        let view = try openPage(#"""
        state rows = []
        ScrollView(anchor: .bottom) {
            List(spacing: 0) {
                for r in rows key r { Media("row:\(r)").frame(height: 50).fillWidth().id("m\(r)") }
            }
        }
        """#, width: 300, height: 400, encoded: true)
        view.media = { _, _ in EmptyControl() }
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 400), deferred: true)
        set(view, "rows", .list((1...40).map { .int($0) }))
        CATransaction.flush()
        return view
    }

    func testRenderMarginsCanWidenAfterStartingNarrow() throws {
        let narrowFirst = try makeView()
        narrowFirst.renderMargins = (0, 0)
        narrowFirst.renderMargins = (0, 240)
        let direct = try makeView()
        direct.renderMargins = (0, 240)
        XCTAssertEqual(narrowFirst.renderMargins.keep, 240)
    }

    func testWithoutTheOptionMediaStayDirectSubviews() throws {
        let view = try makeView()
        let rows = view.elements(where: { $0.kind == .media })
        XCTAssertFalse(rows.isEmpty)
        for e in rows {
            let v = try XCTUnwrap(view.nativeView(id: e.style.id))
            XCTAssertTrue(v.superview === view)
            XCTAssertEqual(v.frame, view.rect(of: e))
        }
    }
}
