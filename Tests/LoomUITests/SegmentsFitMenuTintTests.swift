import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class SegmentsFitMenuTintTests: XCTestCase {
    private func hosted(_ source: String, width: CGFloat = 600) throws -> (LoomMacPageView, NSWindow) {
        let doc = try LoomCompiler.compile(source)
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: width, height: 200))
        let view = openPage(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: width, height: 200))
        window.contentView = view
        view.updateNow()
        addTeardownBlock { window.contentView = nil }
        return (view, window)
    }

    private func rightClick(_ view: LoomMacPageView, _ window: NSWindow, segment index: Int, id: String = "s") throws {
        let element = try XCTUnwrap(view.element(id: id))
        let slot = try XCTUnwrap(segmentSelection(view, id).slots.dropFirst(index).first)
        let point = CGPoint(x: element.frame.minX + slot.midX, y: element.frame.minY + slot.midY)
        let event = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: view.convert(point, to: nil), modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        view.rightMouseDown(with: event)
        view.updateNow()
    }

    func testFitSizesTitlesOnlySegmentsToTheirContentWithoutTheFloor() throws {
        let (v, _) = try hosted("""
        VStack(alignment: .leading) {
            Segments(titles: ["A", "B"], selected: 0).id("plain")
            Segments(titles: ["A", "B"], selected: 0, fit: true).id("fit")
        }
        """)
        let plain = try XCTUnwrap(v.element(id: "plain"))
        let fit = try XCTUnwrap(v.element(id: "fit"))
        let widths = ["A", "B"].map { ceil(v.text.box(for: TextKey(text: $0, font: FontSpec(size: 14, weight: "medium"), lineLimit: 1, align: .start, strike: false, underline: false)).size.width) + 32 }
        let content = widths.reduce(6, +)
        XCTAssertEqual(plain.frame.width, 2 * 68 + 6)
        XCTAssertEqual(fit.frame.width, content)
        XCTAssertLessThan(fit.frame.width, plain.frame.width)
        XCTAssertEqual((try segmentSelection(v, "fit")).slots.map(\.width), widths)
    }

    func testFitSegmentsScrollWhenTheirTitlesDoNotFit() throws {
        let (v, _) = try hosted("""
        VStack(alignment: .leading) {
            Segments(titles: ["Posts", "Media", "Files", "Links", "Voice", "Music", "Groups"], selected: 6, fit: true).id("s")
        }
        """, width: 260)
        let e = try XCTUnwrap(v.element(id: "s"))
        let frame = v.rect(of: e)
        let strip = try segmentInteraction(v, "s")
        XCTAssertEqual(frame.width, 260)
        XCTAssertGreaterThan(strip.limit, 0)
        XCTAssertEqual(strip.offset, strip.limit)
        let slots = (try segmentSelection(v, "s")).slots
        XCTAssertEqual(try XCTUnwrap(slots.first).minX, 3 - CGFloat(strip.limit), accuracy: 0.5)
        XCTAssertEqual(try XCTUnwrap(slots.last).maxX, frame.width - 3, accuracy: 0.5)
    }

    func testATintedGlassDrawsWhiteTitlesAndAWhitePillAtFifteenPercent() throws {
        let (v, _) = try hosted("""
        state tint = nil
        VStack(alignment: .leading) {
            Segments(titles: ["One", "Two"], selected: 0).glass(tint: tint, tintAlpha: 0.88).id("s")
        }
        """)
        func pillColor() throws -> CGColor {
            let frame = try XCTUnwrap(segmentSelection(v, "s").frame)
            func pill(in layer: CALayer) -> CALayer? {
                if layer.backgroundColor != nil, layer.cornerRadius > 0, layer.bounds.size == frame.size { return layer }
                return layer.sublayers?.lazy.compactMap { pill(in: $0) }.first
            }
            let layer = try XCTUnwrap(v.attachmentLayers(id: "s").lazy.compactMap { pill(in: $0) }.first)
            return try XCTUnwrap(layer.backgroundColor)
        }
        XCTAssertEqual(try pillColor().alpha, 0.075, accuracy: 0.001)
        v.runtime.set("tint", .string("#3B4F7A"))
        v.updateNow()
        let tinted = try XCTUnwrap(pillColor().converted(to: CGColorSpace(name: CGColorSpace.sRGB)!, intent: .defaultIntent, options: nil))
        XCTAssertEqual(tinted.alpha, 0.15, accuracy: 0.001)
        XCTAssertEqual(tinted.components?[0] ?? 0, 1, accuracy: 0.001)
        XCTAssertEqual(tinted.components?[2] ?? 0, 1, accuracy: 0.001)
        v.runtime.set("tint", .null)
        v.updateNow()
        XCTAssertEqual(try pillColor().alpha, 0.075, accuracy: 0.001)
    }

    func testRetainedSegmentActionsCheckTheCurrentOptions() throws {
        let (view, _) = try hosted("""
        state titles = ["All", "Missed", "Outgoing"]
        state filter = 0
        Segments(titles: titles, binding: $filter).id("s")
        """)
        let element = try XCTUnwrap(view.element(id: "s"))
        let outgoing = try XCTUnwrap(spokenActions(view, element).last?.handler)
        view.runtime.set("titles", .list([.string("All"), .string("Missed")]))
        view.updateNow()
        XCTAssertFalse(outgoing())
        XCTAssertEqual(view.runtime.value(of: "filter")?.asInt, 0)
        view.runtime.set("titles", .list([.string("All"), .string("Missed"), .string("Incoming")]))
        view.updateNow()
        XCTAssertFalse(outgoing())
        XCTAssertEqual(spokenActions(view, element).last?.handler?(), true)
        XCTAssertEqual(view.runtime.value(of: "filter")?.asInt, 2)
    }

    func testRemovedSegmentCannotBePickedOnRelease() throws {
        let (view, _) = try hosted("""
        state titles = ["All", "Missed", "Outgoing"]
        state filter = 0
        Segments(titles: titles, binding: $filter, position: 0.5).frame(width: 400).onChange { emit("pick", newValue) }.id("s")
        """)
        let element = try XCTUnwrap(view.element(id: "s"))
        var now = Date().timeIntervalSince1970
        let slot = try XCTUnwrap(segmentSelection(view, "s").slots.last)
        let point = CGPoint(x: element.frame.minX + slot.midX, y: element.frame.minY + slot.midY)
        var picks: [Int] = []
        view.onEmit = { name, args in if name == "pick", case let .int(index)? = args.first { picks.append(index) } }
        view.mouseDown(with: event(view, .leftMouseDown, point))
        view.runtime.set("titles", .list([.string("All"), .string("Missed")]))
        view.updateNow()
        XCTAssertTrue(view.rect(of: element).contains(point))
        view.mouseUp(with: event(view, .leftMouseUp, point))
        view.updateNow()
        XCTAssertTrue(picks.isEmpty)
        XCTAssertEqual(view.runtime.value(of: "filter"), .int(0))
        view.updateNow()
        now += 1
        _ = view.display.advance(to: now)
        let state = try segmentSelection(view, "s")
        XCTAssertFalse(state.moving)
        XCTAssertEqual(state.index, 0)
        let slots = (try segmentSelection(view, "s")).slots
        XCTAssertEqual(slots.count, 2)
        XCTAssertEqual(state.frame, CGRect(x: (slots[0].minX + slots[1].minX) / 2, y: slots[0].minY, width: (slots[0].width + slots[1].width) / 2, height: slots[0].height))
    }

    func testOnMenuGetsTheSegmentUnderThePointer() throws {
        let (v, window) = try hosted("""
        state picked = -2
        state taps = 0
        VStack(alignment: .leading) {
            Segments(titles: ["One", "Two", "Three"], selected: 0).onMenu { picked = segment }.onTap { taps += 1 }.id("s")
        }
        """)
        try rightClick(v, window, segment: 2)
        XCTAssertEqual(v.runtime.value(of: "picked"), .int(2))
        try rightClick(v, window, segment: 0)
        XCTAssertEqual(v.runtime.value(of: "picked"), .int(0))
        XCTAssertEqual(v.runtime.value(of: "taps"), .int(0))
    }

    func testOnMenuOutsideASegmentsGetsMinusOneAndOtherViewsStillGetTheirPoint() throws {
        let (v, window) = try hosted("""
        state picked = -2
        state px = -1
        VStack(alignment: .leading) {
            Segments(titles: ["One", "Two"], selected: 0).id("s")
            Rect().frame(width: 100, height: 40).onMenu { picked = segment
                px = x }.id("r")
        }
        """)
        let e = try XCTUnwrap(v.element(id: "r"))
        let frame = v.absoluteFrame(e)
        let event = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: NSPoint(x: frame.minX + 30, y: v.bounds.height - frame.midY), modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        v.rightMouseDown(with: event)
        v.updateNow()
        XCTAssertEqual(v.runtime.value(of: "picked"), .int(-1))
        XCTAssertEqual(v.runtime.value(of: "px")?.asDouble ?? -1, 30, accuracy: 0.5)
    }

    func testOverflowingSegmentsOwnHorizontalSwipes() throws {
        let source = """
        VStack(alignment: .leading) {
            Segments(titles: ["Posts", "Media", "Files", "Links", "Voice", "Music", "Groups"], selected: 0, fit: true).id("s")
        }
        """
        let (narrow, _) = try hosted(source, width: 260)
        let (wide, _) = try hosted(source, width: 900)
        func center(_ v: LoomMacPageView) throws -> NSPoint {
            let frame = v.absoluteFrame(try XCTUnwrap(v.element(id: "s")))
            return v.convert(NSPoint(x: frame.midX, y: frame.midY), to: nil)
        }
        XCTAssertTrue(narrow.ownsHorizontalSwipe(atWindowPoint: try center(narrow), edgeZone: { _ in 0 }))
        XCTAssertFalse(wide.ownsHorizontalSwipe(atWindowPoint: try center(wide), edgeZone: { _ in 0 }))
    }

    func testAFractionalPositionScrollsTheMovingPillIntoView() throws {
        let (v, _) = try hosted("""
        state pos = 0
        VStack(alignment: .leading) {
            Segments(titles: ["Posts", "Media", "Files", "Links", "Voice", "Music", "Groups"], selected: 0, position: pos, fit: true).id("s")
        }
        """, width: 260)
        let frame = v.rect(of: try XCTUnwrap(v.element(id: "s")))
        XCTAssertEqual(try segmentInteraction(v, "s").offset, 0)
        v.runtime.set("pos", .double(5.5))
        v.updateNow()
        let pill = try XCTUnwrap(segmentSelection(v, "s").frame)
        XCTAssertGreaterThan(try segmentInteraction(v, "s").offset, 0)
        XCTAssertLessThanOrEqual(pill.maxX, frame.width - 3 + 0.5)
        XCTAssertGreaterThanOrEqual(pill.minX, 3 - 0.5)
        let slots = (try segmentSelection(v, "s")).slots
        XCTAssertEqual(pill.midX, (slots[5].midX + slots[6].midX) / 2, accuracy: 0.5)
    }

    func testAPositionGivenWithTheFirstSelectionPlacesThePill() throws {
        let (v, _) = try hosted("""
        VStack(alignment: .leading) {
            Segments(titles: ["One", "Two", "Three"], selected: 1, position: 1.5).id("s")
        }
        """)
        let slots = (try segmentSelection(v, "s")).slots
        guard slots.count == 3 else { return XCTFail("Missing segment slots") }
        XCTAssertEqual(try XCTUnwrap(segmentSelection(v, "s").frame).midX, (slots[1].midX + slots[2].midX) / 2, accuracy: 0.5)
        XCTAssertGreaterThan(try XCTUnwrap(segmentSelection(v, "s").frame).midX, slots[1].midX + 1)
    }
}
