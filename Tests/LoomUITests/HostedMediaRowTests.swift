import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class HostedRow: EmptyControl {
    let source: String
    var updates = 0
    init(_ source: String) { self.source = source; super.init() }
    override func update(_ element: Element, theme: LoomTheme, animated: Bool) { updates += 1 }
}

final class HostedMediaRowTests: LoomUITestCase {
    private func makeView(_ source: String, state: [String: Value] = [:], heights: @escaping (String, CGFloat) -> CGFloat, made: @escaping (HostedRow) -> Void = { _ in }) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 400, state: state, encoded: true)
        view.media = { e, _ in
            let row = HostedRow(e.style.image)
            made(row)
            return row
        }
        view.mediaMeasure = { e, width in CGSize(width: width, height: heights(e.style.image, width)) }
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 400), deferred: true)
        view.updateNow()
        return view
    }

    private func media(_ view: LoomMacPageView) -> [Element] {
        view.elements(where: { $0.kind == .media })
    }

    func testTheHostSizesAMediaRowWithoutAHeight() throws {
        var asked: [String: CGFloat] = [:]
        let view = try makeView("""
        state rows = ["a", "b", "c"]
        VStack { List(spacing: 0) { for r in rows key r { Media("chat:\\(r)").fillWidth() } } }
        """, heights: { source, width in
            asked[source] = width
            return source == "chat:b" ? 80 : 40
        })
        let rects = media(view).map { view.rect(of: $0) }
        XCTAssertEqual(rects.map { $0.height }, [40, 80, 40])
        XCTAssertEqual(rects.map { $0.minY }, [rects[0].minY, rects[0].minY + 40, rects[0].minY + 120])
        XCTAssertEqual(asked["chat:a"], rects[0].width, "the host is asked at the row's width")
    }

    func testAFixedFrameIsNotMeasured() throws {
        var asked = 0
        let view = try makeView("""
        VStack { VStack { Media("chat:x").frame(width: 30, height: 20) } }
        """, heights: { _, _ in asked += 1; return 99 })
        XCTAssertEqual(view.rect(of: try XCTUnwrap(media(view).first)).size, NSMakeSize(30, 20))
        XCTAssertEqual(asked, 0)
    }

    func testInvalidatingOneRowRemeasuresItAndMovesTheRest() throws {
        var tall = false
        var made: [HostedRow] = []
        let view = try makeView("""
        state rows = ["a", "b", "c"]
        VStack { List(spacing: 0) { for r in rows key r { Media("chat:\\(r)").fillWidth() } } }
        """, heights: { source, _ in source == "chat:a" && tall ? 100 : 40 }, made: { made.append($0) })
        let before = made.count
        tall = true
        view.invalidateMedia { $0 == "chat:a" }
        let rects = media(view).map { view.rect(of: $0) }
        XCTAssertEqual(rects.map { $0.height }, [100, 40, 40])
        XCTAssertEqual(rects[1].minY - rects[0].minY, 100)
        XCTAssertEqual(made.count, before, "a remeasured row keeps its hosted view")
    }

    func testMediaIsClippedByARoundedClippingAncestor() throws {
        var rows: [HostedRow] = []
        let view = try makeView("""
        VStack(spacing: 0) {
            VStack(spacing: 0) { Media("map").frame(height: 100).fillWidth(); Text("below").padding(10) }.cornerRadius(20).clip()
            VStack(spacing: 0) { Text("above").padding(10); Media("inner").frame(height: 40).fillWidth().padding(h: 20); Text("below").padding(10) }.cornerRadius(20).clip()
        }.padding(h: 20)
        """, heights: { _, _ in 0 }, made: { rows.append($0) })
        let map = try XCTUnwrap(rows.first { $0.source == "map" && $0.view.isDescendant(of: view) })
        let mask = try XCTUnwrap(map.view.layer?.mask as? CAShapeLayer)
        let card = try XCTUnwrap(map.view.superview).convert(map.view.frame, to: view)
        XCTAssertEqual(mask.frame.size, card.size)
        let box = try XCTUnwrap(mask.path?.boundingBox)
        XCTAssertEqual(box.width, card.width, accuracy: 0.5)
        XCTAssertGreaterThan(box.height, card.height, "the card continues below the media, so only its top corners round it")
        let inner = try XCTUnwrap(rows.first { $0.source == "inner" && $0.view.isDescendant(of: view) })
        XCTAssertNil(inner.view.layer?.mask, "media away from the corners is not masked")
    }

    private func shownPart(_ row: HostedRow, in view: LoomMacPageView) throws -> CGRect {
        guard let mask = row.view.layer?.mask as? CAShapeLayer else { return row.view.convert(row.view.bounds, to: view) }
        let part = try XCTUnwrap(mask.path).boundingBoxOfPath.intersection(row.view.bounds)
        return part.isNull || part.isEmpty ? .null : row.view.convert(part, to: view)
    }

    func testMediaOfAScrolledRowIsCutByTheScrollItStandsIn() throws {
        var rows: [HostedRow] = []
        let view = try makeView("""
        VStack(spacing: 0) {
            Text("bar").frame(height: 60)
            ScrollView {
                List(spacing: 0) {
                    for i in range(40) key i { ZStack { Media("chat:\\(i)").frame(width: 20, height: 20) }.frame(height: 40).fillWidth() }
                }
            }.frame(height: 200).fillWidth().id("feed")
            Spacer()
        }
        """, heights: { _, _ in 0 }, made: { rows.append($0) })
        view.scroll(try XCTUnwrap(view.element(id: "feed")), toOffset: 20, animated: false)
        view.updateNow()
        let viewport = CGRect(x: 0, y: 60, width: 300, height: 200)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "feed"))), viewport)
        let mounted = rows.filter { $0.view.superview != nil }
        let parts = try mounted.map { try shownPart($0, in: view) }.filter { !$0.isNull }
        XCTAssertEqual(parts.map(\.height).min(), 10, "the row at the edge shows only the half inside the scroll")
        for part in parts { XCTAssertTrue(viewport.contains(part), "\(part) leaves the scroll") }
        XCTAssertTrue(mounted.contains { $0.view.layer?.mask == nil }, "a row inside the scroll has no mask")
        let edge = try XCTUnwrap(mounted.first { row in (try? shownPart(row, in: view).height) == 10 && row.view.convert(row.view.bounds, to: view).minY < 60 })
        func hit(_ y: CGFloat) -> NSView? { view.hitTest(view.convert(NSPoint(x: 150, y: y), to: view.superview)) }
        XCTAssertTrue(hit(65) === edge.view)
        XCTAssertFalse(hit(55) === edge.view, "the hidden half takes no press")
    }

    func testMediaOfARowThatArrivesByScrollingStaysUnderTheRaisedBar() throws {
        var rows: [HostedRow] = []
        let view = try makeView("""
        ZStack(alignment: .topLeading) {
            ScrollView {
                List(spacing: 0) {
                    for i in range(60) key i { ZStack { Media("chat:\\(i)").frame(width: 20, height: 20) }.frame(height: 40).fillWidth() }
                }
            }.fillWidth().fillHeight().contentInsets(top: 60).id("feed")
            Rect().fill("background").frame(height: 60).fillWidth().zIndex(1).aboveNatives().id("bar")
        }
        """, heights: { _, _ in 0 }, made: { rows.append($0) })
        for offset in stride(from: 0, through: 1200, by: 97) {
            view.scroll(try XCTUnwrap(view.element(id: "feed")), toOffset: CGFloat(offset), animated: false)
            view.updateNow()
            let bar = view.display.upperRoot
            XCTAssertTrue(view.display.hasUpperContent)
            for row in rows where row.view.superview === view {
                let layer = try XCTUnwrap(row.view.layer)
                XCTAssertLessThan(layer.zPosition, bar.zPosition, "at \(offset) a hosted view stands over the bar")
            }
        }
    }
}
