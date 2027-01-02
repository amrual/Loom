import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class SegmentsWheelTests: XCTestCase {
    private static let source = """
    ScrollView {
        VStack(spacing: 0) {
            Rect().frame(height: 300).fillWidth()
            Segments(titles: ["Posts", "Media", "Files", "Links", "Voice", "Music", "Groups"], selected: 0, fit: true).id("s")
            Rect().frame(height: 400).fillWidth()
        }
    }
    """

    private func make() throws -> (LoomMacPageView, Element, CGPoint) {
        let view = try rendered(Self.source, width: 260, height: 400)
        let page = try XCTUnwrap(view.firstScroll())
        let segments = try XCTUnwrap(view.element(id: "s"))
        XCTAssertGreaterThan(try segmentInteraction(view, "s").limit, 0)
        let frame = view.absoluteFrame(segments)
        return (view, page, CGPoint(x: frame.midX, y: frame.midY))
    }

    func testTrackpadReplaySkipsTheSegmentQueueEvenWhenAnEventComesBack() throws {
        let (view, _, _) = try make()
        let first = wheel(dy: -1, phase: 1), second = wheel(dy: -2, phase: 2), last = wheel(dy: -3, phase: 2)
        var seen: [NSEvent] = []
        view.shouldScroll = { [weak view] event in
            seen.append(event)
            if event === first, seen.count == 1 { view?.scrollWheel(with: event) }
            return false
        }
        for event in [first, second, last] { view.scrollWheel(with: event) }
        XCTAssertEqual(seen.map(ObjectIdentifier.init), [first, second, last].map(ObjectIdentifier.init))
    }

    func testClosingTheWindowDropsHeldSegmentEventsAndTheirMotion() throws {
        let (view, _, p) = try make()
        let window = makeWindow(view)
        defer { window.contentView = nil; window.close() }
        view.scrollWheel(with: wheel(dx: -2, phase: 1), at: p)
        NotificationCenter.default.post(name: NSWindow.willCloseNotification, object: window)
        view.scrollWheel(with: wheel(dx: -3, phase: 2), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 0)
    }

    func testReplacingThePageDropsHeldSegmentEventsBeforeTheNextWheel() throws {
        let (view, _, p) = try make()
        view.scrollWheel(with: wheel(dx: -2, phase: 1), at: p)
        let original = view.session.handle?.id
        let document = try LoomCompiler.compile(Self.source + "\n.background(\"#ffffff\")")
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: document)
        XCTAssertNotEqual(view.session.handle?.id, original)
        view.scrollWheel(with: wheel(dx: -3, phase: 2), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 0)
    }

    func testAMouseWheelStillChoosesPerEvent() throws {
        let (view, page, p) = try make()
        view.scrollWheel(with: wheel(dy: -6), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 0)
        XCTAssertEqual(page.scrollOffset.y, 6)
        view.scrollWheel(with: wheel(dx: -15), at: p)
        XCTAssertEqual(try segmentInteraction(view, "s").offset, 15)
    }
}
