import LoomCoreAnimationCA
import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable @_spi(LoomTools) import LoomUI

final class PointerCensusTests: LoomUITestCase {
    static let behaviors = [
        "1. A pointer move over a document with no hover, cursor, link or selectable text looks nothing up, and the lookups come back as soon as an update adds such a view",
        "2. The same move delivered twice (the view's own tracking area and a host that forwards it) is handled once, and again after the document changed under a resting pointer",
    ]

    private func makeView(_ source: String) throws -> LoomMacPageView {
        let frame = NSRect(x: 0, y: 0, width: 300, height: 200)
        let window = makeWindow(frame: frame)
        let container = FlippedContainer(frame: frame)
        let view = openPage(document: try Document(data: LoomCompiler.compile(source).encoded()), frame: container.bounds, trust: .app)
        container.addSubview(view)
        window.contentView = container
        windows.append(window)
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private func move(_ view: LoomMacPageView, _ p: CGPoint, timestamp: TimeInterval) throws -> NSEvent {
        let window = try XCTUnwrap(view.window)
        return try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: view.convert(p, to: nil), modifierFlags: [],
            timestamp: timestamp, windowNumber: window.windowNumber, context: nil, eventNumber: 7, clickCount: 0, pressure: 0))
    }

    func testLookupsFollowWhatTheDocumentHolds() throws {
        let view = try makeView(Self.fixture("pointer-live-content"))
        var pointer1 = view.session.handle?.observe([.string("cursor"), .double(120), .double(110), .bool(false), .bool(false), .null, .bool(false), .bool(false), .bool(false)])
        XCTAssertNil(pointer1?.text().flatMap(LoomHostCursor.named), Self.behaviors[0])
        view.runtime.set("extras", .bool(true))
        view.updateNow()
        var pointer2 = view.session.handle?.observe([.string("cursor"), .double(120), .double(110), .bool(false), .bool(false), .null, .bool(false), .bool(false), .bool(false)])
        XCTAssertEqual(pointer2?.text().flatMap(LoomHostCursor.named), .pointingHand, Self.behaviors[0])
        var pointer3 = view.session.handle?.observe([.string("cursor"), .double(20), .double(20), .bool(false), .bool(false), .null, .bool(false), .bool(false), .bool(false)])
        XCTAssertNil(pointer3?.text().flatMap(LoomHostCursor.named), Self.behaviors[0])
        view.runtime.set("extras", .bool(false))
        view.updateNow()
        var pointer4 = view.session.handle?.observe([.string("cursor"), .double(120), .double(110), .bool(false), .bool(false), .null, .bool(false), .bool(false), .bool(false)])
        XCTAssertNil(pointer4?.text().flatMap(LoomHostCursor.named), Self.behaviors[0])
    }

    func testPointerAndBusyChecksFollowRealizedRows() throws {
        let view = try makeView(Self.fixture("pointer-realized-busy"))
        let scroll = try XCTUnwrap(view.firstScroll())
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertNil(list.lazyRows?[400])
        XCTAssertFalse(view.hasBusyElement)
        view.scroll(scroll, toOffset: 400 * 40, animated: false)
        view.updateNow()
        XCTAssertTrue(adoptPlacedRows(view))
        let row = try XCTUnwrap(list.lazyRows?[400])
        XCTAssertTrue(list.children.contains { $0 === row })
        XCTAssertTrue(view.hasBusyElement)
        view.scroll(scroll, toOffset: 0, animated: false)
        view.runtime.unrealize(list, row: 400)
        view.updateNow()
        XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertNil(list.lazyRows?[400])
        XCTAssertFalse(view.hasBusyElement)
        view.scroll(scroll, toOffset: 400 * 40, animated: false)
        view.updateNow()
        XCTAssertTrue(adoptPlacedRows(view))
        let reused = try XCTUnwrap(list.lazyRows?[400])
        XCTAssertTrue(reused === row)
        var pointer5 = view.session.handle?.observe([.string("cursor"), .double(20), .double(20), .bool(false), .bool(false), .null, .bool(false), .bool(false), .bool(false)])
        XCTAssertNil(pointer5?.text().flatMap(LoomHostCursor.named), "a busy row takes no pointer")
        XCTAssertTrue(view.hasBusyElement)
    }

    func testARepeatedMoveIsHandledOnceUntilTheDocumentChanges() throws {
        let view = try makeView(Self.fixture("pointer-duplicate-hover"))
        let point = CGPoint(x: 50, y: 50)
        let first = try move(view, point, timestamp: 100)
        view.mouseMoved(with: first)
        view.mouseMoved(with: first)
        XCTAssertEqual(int(view, "enters"), 0, Self.behaviors[1])
        view.runtime.set("target", .bool(true))
        view.updateNow()
        view.mouseMoved(with: try move(view, point, timestamp: 100))
        XCTAssertEqual(int(view, "enters"), 1, Self.behaviors[1])
        view.mouseMoved(with: try move(view, point, timestamp: 100))
        XCTAssertEqual(int(view, "enters"), 1, Self.behaviors[1])
        view.mouseMoved(with: try move(view, CGPoint(x: 200, y: 150), timestamp: 101))
        view.mouseMoved(with: try move(view, point, timestamp: 102))
        XCTAssertEqual(int(view, "enters"), 2, Self.behaviors[1])
    }

}
