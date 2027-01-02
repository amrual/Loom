import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class ProjectedRow: LoomHostedControl, LoomSceneProjectedControl {
    let projectedView: any LoomPageView
    private let page: LoomApplicationPage
    var drawing: [CALayer] { projectedView.layer?.sublayers ?? [] }

    init(_ document: Document) {
        page = LoomApplicationPage(id: "row", document: document, context: LoomUIContext(theme: .light, localize: { $0 }), initialState: [:],
                                   frame: NSRect(x: 0, y: 0, width: 40, height: 40), trust: .app)
        projectedView = page.platformView
        super.init(projectedView)
    }

    override func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {
        if projectedView.frame.size != element.frame.size { projectedView.setFrameSize(element.frame.size) }
        projectedView.updateNow()
    }
}

final class SceneProjectionTests: LoomUITestCase {
    private func makeView(follow: Bool) throws -> (LoomMacPageView, [ProjectedRow]) {
        let inner = try Document(data: LoomCompiler.compile(##"Rect().fill("#ff0000").frame(width: 40, height: 40)"##).encoded())
        let document = try LoomCompiler.compile(#"""
        state rows = []
        \#(follow ? "ScrollView" : "VStack") {
            List(spacing: 0) {
                for r in rows key r { HStack { Media("row:\(r)").frame(width: 40, height: 40).id("m\(r)") }.frame(height: 50).fillWidth() }
            }
        }
        """#)
        var made: [ProjectedRow] = []
        let view = openPage(document: try Document(data: document.encoded()), initialState: ["rows": .list((1...20).map { .int($0) })],
                            frame: CGRect(x: 0, y: 0, width: 300, height: 400), media: { _, _ in
            let row = ProjectedRow(inner)
            made.append(row)
            return row
        }, trust: .app, rendersInitially: false)
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 400), deferred: true)
        view.updateNow()
        CATransaction.flush()
        return (view, made)
    }

    func testFollowedLoomControlsDrawInsideTheScrollContent() throws {
        let (view, rows) = try makeView(follow: true)
        XCTAssertFalse(rows.isEmpty)
        let initial = try XCTUnwrap(rows.first?.projectedView as? LoomMacPageView)
        let content = try XCTUnwrap(view.layer)
        for row in rows {
            let plane = try XCTUnwrap((row.projectedView as? LoomMacPageView)?.content.superlayer)
            XCTAssertTrue(plane.superlayer === content)
            XCTAssertTrue(plane === row.view.layer)
            XCTAssertEqual(plane.frame, row.view.frame)
        }
        let before = try XCTUnwrap(initial.content.superlayer).frame
        view.scroll(try XCTUnwrap(view.firstScroll()), by: 30)
        view.updateNow()
        CATransaction.flush()
        if let plane = initial.content.superlayer {
            XCTAssertEqual(plane.frame, before.offsetBy(dx: 0, dy: -30))
            XCTAssertTrue(plane.superlayer === content)
        }

        let screen = try XCTUnwrap(view.layer)
        let red = rows.compactMap { row -> CGRect? in
            guard let plane = (row.projectedView as? LoomMacPageView)?.content.superlayer else { return nil }
            let rect = plane.convert(plane.bounds, to: screen)
            return rect.intersects(screen.bounds) && !plane.isHidden ? rect : nil
        }
        let shown = rows.compactMap { row -> CGRect? in
            let rect = row.view.convert(row.view.bounds, to: view)
            return rect.intersects(view.bounds) && !row.view.isHidden ? rect : nil
        }
        XCTAssertFalse(red.isEmpty)
        XCTAssertEqual(Set(red.map { $0.origin.y.rounded() }), Set(shown.map { $0.origin.y.rounded() }))

        view.runtime.set("rows", .list([]))
        view.updateNow()
        CATransaction.flush()
        for row in rows {
            XCTAssertNil(row.view.superview)
            XCTAssertTrue((row.projectedView as? LoomMacPageView)?.content.superlayer === row.projectedView.layer)
        }
    }

    func testAProjectedControlKeepsTheRoundedClipOfItsTile() throws {
        let inner = try Document(data: LoomCompiler.compile(##"Rect().fill("#ff0000").frame(width: 40, height: 40)"##).encoded())
        let view = try openPage("""
        state radius = 10
        ScrollView { VStack { ZStack { Media("tile").frame(width: 40, height: 40) }.frame(width: 40, height: 40).cornerRadius(radius).clip() } }
        """, width: 100, height: 100, encoded: true)
        let row = ProjectedRow(inner)
        view.media = { _, _ in row }
        keepWindow(view, deferred: true)
        view.updateNow()
        let plane = try XCTUnwrap((row.projectedView as? LoomMacPageView)?.content.superlayer)
        XCTAssertTrue(plane === row.view.layer)
        let mask = try XCTUnwrap(plane.mask as? CAShapeLayer)
        XCTAssertEqual(mask.path, CGPath(roundedRect: plane.bounds, cornerWidth: 10, cornerHeight: 10, transform: nil))
        set(view, "radius", .int(6))
        XCTAssertEqual(mask.path, CGPath(roundedRect: plane.bounds, cornerWidth: 6, cornerHeight: 6, transform: nil))
    }

    func testControlsOutsideAFollowedScrollKeepTheirOwnLayers() throws {
        let (view, rows) = try makeView(follow: false)
        XCTAssertFalse(rows.isEmpty)
        for row in rows {
            XCTAssertTrue(row.view.superview === view)
            XCTAssertTrue((row.projectedView as? LoomMacPageView)?.content.superlayer === row.projectedView.layer)
        }
    }
}
