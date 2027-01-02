#if DEBUG && os(macOS)
import AppKit
import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class RustRowReorderTests: RustPageTestCase {
    private let source = #"""
    state rows = ["#ff0000", "#00ff00", "#0000ff", "#ffff00"]
    VStack(spacing: 0) {
        for color in rows key color {
            ZStack(alignment: .topLeading) { Rect().fill(color).fillWidth().fillHeight() }
                .frame(height: 40).fillWidth()
        }.onMove {
            rows = ["#00ff00", "#0000ff", "#ff0000", "#ffff00"]
            emit("move", from, to)
        }
    }.fillWidth().fillHeight()
    """#

    func testTheLiftFollowsThePointerAndTheNeighborsFillTheGap() throws {
        let points: [CGPoint] = [CGPoint(x: 150, y: 20), CGPoint(x: 150, y: 60), CGPoint(x: 150, y: 100)]
        _ = try playPage(source, size: CGSize(width: 200, height: 160), at: points, rasterScale: 1) { hand in
            var moves: [[Int]] = []
            hand.view.onEmit = { name, args in if name == "move" { moves.append(args.compactMap(\.asInt)) } }
            let original = try XCTUnwrap(hand.seen.first?.colors)
            XCTAssertEqual(Set(original).count, points.count)
            try hand.send(.leftMouseDown, 150, 20)
            try hand.send(.leftMouseDragged, 150, 104)
            try hand.look("lifted")
            XCTAssertEqual(hand.seen.last?.colors, [original[1], original[2], original[0]])
            XCTAssertNotNil(hand.view.display.liftRoot)
            XCTAssertTrue(moves.isEmpty)
            try hand.send(.leftMouseUp, 150, 104)
            try hand.look("landed")
            XCTAssertEqual(moves, [[0, 2]])
            XCTAssertEqual(hand.seen.last?.colors, [original[1], original[2], original[0]])
        }
    }

    func testEscapeCancelsTheDragAndStopsScrollingAtTheEdge() throws {
        let source = """
        ScrollView {
            List(spacing: 0) {
                for row in range(50) key row {
                    Rect().fill(.accent).frame(height: 40).fillWidth()
                }.onMove { emit("move", from, to) }
            }
        }.fillWidth().fillHeight().id("rows")
        """
        _ = try playPage(source, size: CGSize(width: 200, height: 160)) { hand in
            let view = hand.view
            let window = try XCTUnwrap(view.window)
            var moved = false
            view.onEmit = { name, _ in if name == "move" { moved = true } }
            _ = try XCTUnwrap(view.scrollView("rows"))
            try hand.send(.leftMouseDown, 100, 20)
            try hand.send(.leftMouseDragged, 100, 60)
            try hand.send(.leftMouseDragged, 100, 170)
            view.updateNow()
            let atEdge = try XCTUnwrap(view.scrollView("rows")).scrollOffset.y
            try hand.look("scrolled")
            XCTAssertGreaterThan(try XCTUnwrap(view.scrollView("rows")).scrollOffset.y, atEdge)
            XCTAssertNotNil(view.display.liftRoot)
            let escape = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                characters: "\u{1B}", charactersIgnoringModifiers: "\u{1B}", isARepeat: false, keyCode: 53))
            NSApplication.shared.sendEvent(escape)
            XCTAssertEqual(view.session.handle?.motion.map { $0.flags & 32 != 0 }, false)
            view.updateNow()
            let stopped = try XCTUnwrap(view.scrollView("rows")).scrollOffset.y
            try hand.look("cancelled")
            XCTAssertEqual(try XCTUnwrap(view.scrollView("rows")).scrollOffset.y, stopped, accuracy: 1)
            try hand.send(.leftMouseUp, 100, 170)
            XCTAssertFalse(moved)
        }
    }

    func testTheHostedViewFollowsTheDragAndItsLiftHostLeavesWithTheDocument() throws {
        let source = source.replacingOccurrences(of: "Rect().fill(color).fillWidth().fillHeight()", with: #"""
        Rect().fill(color).fillWidth().fillHeight()
        if color == "#ff0000" { Media("sample").frame(width: 30, height: 30).id("clip") }
        """#)
        let replacement = try Document(data: LoomCompiler.compile("Rect().fillWidth().fillHeight()").encoded())
        enum Replacement { case none, lifting, landing }
        for phase in [Replacement.none, .lifting, .landing] {
            _ = try playPage(source, size: CGSize(width: 200, height: 160)) { hand in
                let view = hand.view
                view.media = { _, _ in EmptyControl(followsMotion: true) }
                view.updateNow()
                try hand.look("mounted", after: 0.2)
                let native = try XCTUnwrap(view.nativeView(id: "clip"))
                let start = native.convert(native.bounds, to: view).minY
                try hand.send(.leftMouseDown, 150, 20)
                try hand.send(.leftMouseDragged, 150, 104)
                try hand.look("lifted")
                XCTAssertEqual(native.convert(native.bounds, to: view).minY - start, 84, accuracy: 1)
                if phase != .lifting { try hand.send(.leftMouseUp, 150, 104) }
                guard phase != .none else {
                    try hand.look("landed")
                    XCTAssertEqual(native.convert(native.bounds, to: view).minY - start, 80, accuracy: 1)
                    return
                }
                let host = try XCTUnwrap(view.display.liftRoot)
                XCTAssertEqual(view.windowPress != nil, phase == .lifting)
                view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: replacement)
                XCTAssertNil(host.superlayer)
            }
        }
    }
}
#endif
