import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class MediaContainerClipTests: LoomUITestCase {
    func testPassiveSlotReceivesMediaUpdates() throws {
        let slot = LoomViewSlot(EmptyControl().view)
        slot.hitPolicy = .none
        var sources: [String] = []
        slot.onUpdate = { sources.append($0.style.image) }
        let doc = try LoomCompiler.compile(#"state icon = "idle"\#nMedia(icon).frame(width: 18, height: 18)"#)
        let view = openPage(document: try Document(data: doc.encoded()), frame: CGRect(x: 0, y: 0, width: 18, height: 18), media: { _, _ in slot })
        view.updateNow()
        XCTAssertEqual(sources.last, "idle")
        XCTAssertEqual((slot as LoomNativeControl).hitPolicy, .none)
        view.runtime.set("icon", .string("active"))
        view.updateNow()
        XCTAssertEqual(sources.last, "active")
    }

    func testNativeMediaTracksChangingPathAtConstantSize() throws {
        let slot = EmptyControl()
        let doc = try LoomCompiler.compile(#"""
        state shaped = true
        ZStack {
            Media("preview").frame(width: 80, height: 80)
        }.frame(width: 80, height: 80).clip().mask(path: shaped ? "M40 0L80 40L40 80L0 40Z" : nil)
        """#)
        let view = openPage(document: doc, frame: CGRect(x: 0, y: 0, width: 80, height: 80), media: { _, _ in slot })
        view.updateNow()
        let path = try XCTUnwrap((slot.view.layer?.mask as? CAShapeLayer)?.path)
        XCTAssertTrue(path.contains(CGPoint(x: 40, y: 40)))
        XCTAssertFalse(path.contains(CGPoint(x: 4, y: 4)))
        view.runtime.set("shaped", .bool(false))
        view.updateNow()
        XCTAssertNil(slot.view.layer?.mask)
    }

    func testNativeSlotClipsToRectangularViewportWithoutResizing() throws {
        let viewport = #"""
        ZStack(alignment: .topLeading) {
            VStack(spacing: 0) {
                VStack(spacing: 0) { Media("rows").fillWidth().fillHeight() }
                    .frame(height: 723).fillWidth().margin(top: -top)
            }.frame(height: 723 - top).fillWidth().clip().margin(top: top)
        }.fillWidth().frame(height: 723)
        """#
        let frame = CGRect(x: 0, y: 0, width: 328, height: 723)
        for content in [viewport, "ScrollView { \(viewport) }.fillWidth().fillHeight()"] {
            let doc = try LoomCompiler.compile("state top = 54\n" + content)
            let view = openPage(document: try Document(data: doc.encoded()), frame: frame)
            let slot = LoomViewSlot(EmptyControl().view)
            view.media = { _, _ in slot }
            keepWindow(view, frame: frame, deferred: true)
            view.updateNow()
            XCTAssertEqual(slot.view.frame, frame)
            let mask = try XCTUnwrap(slot.view.layer?.mask as? CAShapeLayer)
            let path = try XCTUnwrap(mask.path)
            let visible = slot.view.convert(path.boundingBoxOfPath, to: view)
            XCTAssertEqual(visible, CGRect(x: 0, y: 54, width: 328, height: 669))
            func hitRows(_ y: CGFloat) -> Bool {
                view.hitTest(view.convert(CGPoint(x: 40, y: y), to: view.superview)) === slot.view
            }
            XCTAssertFalse(hitRows(53))
            XCTAssertTrue(hitRows(55))
            view.runtime.set("top", .int(0))
            view.updateNow()
            XCTAssertEqual(slot.view.frame, frame)
            XCTAssertNil(slot.view.layer?.mask)
            XCTAssertTrue(hitRows(53))
        }
    }
}
