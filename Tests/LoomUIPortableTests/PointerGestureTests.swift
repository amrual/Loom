import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class PointerGestureTests: XCTestCase {
    private let size = CGSize(width: 400, height: 300)

    func testOnlyAnElasticTopEdgeStretchesUnderTheFingers() throws {
        for edge in ["top", "bottom", "none"] {
            let page = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
            ScrollView { Rect().frame(width: 200, height: 1000) }.fillWidth().fillHeight().elastic("\(edge)").id("feed")
            """), trust: .app))
            XCTAssertTrue(page.render([200, 200, 0, 1, 1, .int(4096 | 16777216), .null, 1], []))
            XCTAssertNotNil(page.pointer([3, 100, 100, 0, 40, 1, 0, true, 0, false], window: .zero, flags: 0, time: 0.1))
            let scroll = try XCTUnwrap(page.handle?.motion?.scrolls.first)
            XCTAssertEqual(scroll.isPulled, edge == "top", edge)
            XCTAssertGreaterThan(scroll.offset.y, -40)
            if edge == "top" { XCTAssertLessThan(scroll.offset.y, 0) }
            else { XCTAssertEqual(scroll.offset.y, 0) }
        }
    }

    func testRestingFingersKeepOneLiveScrollUntilLift() throws {
        let page = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        state live = []
        on liveScroll(phase) { if phase != "changed" { live = live + [phase] } }
        ScrollView { Rect().frame(width: 200, height: 1000) }.fillWidth().fillHeight().id("feed")
        """), trust: .app))
        func frame(_ time: Double) {
            XCTAssertTrue(page.render([200, 200, .double(time), 1, 1, .int(4096 | 16777216), .null, 1], []))
        }
        func wheel(_ time: Double, _ dy: Int, _ phase: Int) {
            XCTAssertNotNil(page.pointer([3, 100, 100, 0, .int(dy), .int(phase), 0, true, 0, false], window: .zero, flags: 0, time: time))
        }
        frame(0)
        wheel(0, 0, 1)
        XCTAssertEqual(page.value(of: "live"), [])
        wheel(0.1, -20, 4)
        XCTAssertEqual(page.value(of: "live"), ["began"])
        frame(1)
        XCTAssertEqual(page.value(of: "live"), ["began"])
        wheel(2, -20, 4)
        XCTAssertEqual(page.value(of: "live"), ["began"])
        wheel(4, 0, 8)
        frame(4.1)
        XCTAssertEqual(page.value(of: "live"), ["began", "ended"])
    }

    private func surface(_ handlers: String, rightToLeft: Bool = false) throws -> LoomRustSession {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state log = []
        state scale = 1.0
        state angle = 0.0
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50)
                \(handlers)
        }
        """), measurer: FixedTextMeasurer(text: .zero))
        session.engine.rightToLeft = rightToLeft
        _ = session.layout(in: size)
        XCTAssertTrue(session.runtime.render([400, 300, 0, 1, 1, .int(rightToLeft ? 2 : 0), .null, 1], []))
        return session.runtime
    }

    func testADragReportsItsPathOnceItPassesTheThreshold() throws {
        let page = try surface(".onDrag { log = log + [[dx, dy, x, y, vx, vy, began, ended]] }")
        XCTAssertNotNil(page.pointer([0, 130, 70, 1], window: .zero, flags: 0, time: 1))
        XCTAssertNotNil(page.pointer([6, 132, 70, 3], window: .zero, flags: 0, time: 1.25))
        XCTAssertEqual(page.value(of: "log"), [])
        XCTAssertNotNil(page.pointer([6, 150, 90, 3], window: .zero, flags: 0, time: 1.3125))
        XCTAssertNotNil(page.pointer([1, 170, 90, .null, false, 1], window: .zero, flags: 0, time: 1.375))
        XCTAssertEqual(page.value(of: "log"), [
            [20.0, 20.0, 30.0, 20.0, 288.0, 320.0, true, false],
            [40.0, 20.0, 30.0, 20.0, 320.0, 0.0, false, true],
        ])
        XCTAssertNotNil(page.pointer([6, 160, 95, 3], window: .zero, flags: 0, time: 1.5))
        XCTAssertEqual(page.value(of: "log")?.asList?.count, 2)
    }

    func testAClickOnADragSurfaceIsNotADrag() throws {
        let page = try surface(".onDrag { log = log + [dx] }")
        for x in [130, 350] {
            XCTAssertNotNil(page.pointer([0, .int(x), 70, 1], window: .zero, flags: 0, time: 1))
            XCTAssertNotNil(page.pointer([1, .int(x), 70, .null, false, 1], window: .zero, flags: 0, time: 2))
            XCTAssertEqual(page.value(of: "log"), [])
        }
    }

    func testADragNamesTheHeldModifiers() throws {
        let page = try surface(".onDrag { log = modifiers }")
        let flags: LoomModifierFlags = [.control, .shift, .command, .option]
        XCTAssertNotNil(page.pointer([0, 130, 70, 1], window: .zero, flags: 0, time: 1))
        XCTAssertNotNil(page.pointer([6, 350, 250, 3], window: .zero, flags: flags.rawValue, time: 2))
        XCTAssertEqual(page.value(of: "log"), ["shift", "cmd", "option", "ctrl"])
        XCTAssertNotNil(page.pointer([1, 350, 250, .null, false, 1], window: .zero, flags: LoomModifierFlags.option.rawValue, time: 3))
        XCTAssertEqual(page.value(of: "log"), ["option"])
    }

    func testRightToLeftMirrorsTheHorizontalAxis() throws {
        let page = try surface(".onDrag { log = log + [[dx, dy, x, y, vx, began, ended, modifiers]] }", rightToLeft: true)
        XCTAssertEqual(page.root.layoutChildren.first?.frame.minX, 220)
        let shift = LoomModifierFlags.shift.rawValue
        XCTAssertNotNil(page.pointer([0, 230, 70, 1], window: .zero, flags: shift, time: 1))
        XCTAssertNotNil(page.pointer([6, 250, 80, 3], window: .zero, flags: shift, time: 1.0625))
        XCTAssertEqual(page.value(of: "log"), [[-20.0, 10.0, 70.0, 20.0, -320.0, true, false, ["shift"]]])
        XCTAssertNotNil(page.pointer([1, 250, 80, .null, false, 1], window: .zero, flags: 0, time: 1.25))
        XCTAssertEqual(page.value(of: "log")?.asList?.last, [-20.0, 10.0, 70.0, 20.0, 0.0, false, true, []])
    }

    func testZeroThresholdDragFinishesAfterAnyMovement() throws {
        for (threshold, x, expected) in [(0, 130.0, 0), (3, 130.5, 0), (0, 130.5, 1)] {
            let page = try surface(".onDrag { log = log + [ended] }")
            XCTAssertNotNil(page.pointer([0, 130, 70, 1], window: .zero, flags: 0, time: 1, threshold: Double(threshold)))
            XCTAssertNotNil(page.pointer([1, .double(x), 70, .null, false, 1], window: .zero, flags: 0, time: 2, threshold: Double(threshold)))
            XCTAssertEqual(page.value(of: "log")?.asList?.count, expected)
        }
    }

    func testDragVelocityUsesRecentSamplesOnly() throws {
        let page = try surface(".onDrag { log = log + [[vx, vy]] }")
        XCTAssertNotNil(page.pointer([0, 130, 70, 1], window: .zero, flags: 0, time: 0))
        XCTAssertNotNil(page.pointer([6, 230, 70, 3], window: .zero, flags: 0, time: 1))
        XCTAssertNotNil(page.pointer([6, 240, 75, 3], window: .zero, flags: 0, time: 1.05))
        let last = try XCTUnwrap(page.value(of: "log")?.asList?.last?.asList)
        XCTAssertEqual(try XCTUnwrap(last.first?.asDouble), 200, accuracy: 0.001)
        XCTAssertEqual(try XCTUnwrap(last.last?.asDouble), 100, accuracy: 0.001)
        XCTAssertNotNil(page.pointer([1, 240, 75, .null, false, 1], window: .zero, flags: 0, time: 1.2))
        XCTAssertEqual(page.value(of: "log")?.asList?.last, [0.0, 0.0])
    }

    func testADragAndAPressFollowTheirLazyRow() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state items = map(range(0, 300), i => ["id": i, "v": i])
        state log = []
        state released = -1
        ScrollView {
            LazyGrid(columns: 3, spacing: 2, cellHeight: 60) {
                for it in items key it.id {
                    Rect().fillWidth().frame(height: 60)
                        .onPress { if !pressed { released = it.v } }
                        .onDrag { log = log + [it.v] }
                }
            }
        }
        """), measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
        let page = session.runtime
        XCTAssertTrue(session.runtime.render([400, 300, 0, 1, 1, 0, .null, 1], []))
        XCTAssertNotNil(page.pointer([0, 20, 20, 1], window: .zero, flags: 0, time: 1))
        XCTAssertNotNil(page.pointer([6, 40, 20, 3], window: .zero, flags: 0, time: 2))
        page.set("items", .list((0..<300).map { .record(["id": .int($0), "v": .int($0 + 1000)]) }))
        XCTAssertTrue(session.runtime.render([400, 300, 0, 1, 1, 0, .null, 1], []))
        XCTAssertNotNil(page.pointer([6, 60, 30, 3], window: .zero, flags: 0, time: 3))
        XCTAssertNotNil(page.pointer([1, 60, 30, .null, false, 1], window: .zero, flags: 0, time: 4))
        XCTAssertEqual(page.value(of: "log"), [0, 1000, 1000])
        XCTAssertEqual(page.value(of: "released"), 1000)
    }

    func testADragFinishesOnItsOwnRowWhenTheKeyIsGone() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state items = [1, 2, 3]
        state log = []
        ScrollView {
            List(spacing: 0) { for it in items key it { Rect().fillWidth().frame(height: 40).onDrag { log = log + [it] } } }
        }
        """), measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
        let page = session.runtime
        XCTAssertTrue(session.runtime.render([400, 300, 0, 1, 1, 0, .null, 1], []))
        XCTAssertNotNil(page.pointer([0, 20, 60, 1], window: .zero, flags: 0, time: 1))
        XCTAssertNotNil(page.pointer([6, 40, 60, 3], window: .zero, flags: 0, time: 2))
        page.set("items", [1, 3])
        XCTAssertTrue(session.runtime.render([400, 300, 0, 1, 1, 0, .null, 1], []))
        XCTAssertNotNil(page.pointer([1, 60, 60, .null, false, 1], window: .zero, flags: 0, time: 3))
        XCTAssertEqual(page.value(of: "log"), [2, 2])
    }

    func testAPinchDuringADragStaysWithTheDraggedElement() throws {
        let page = try surface("""
        .onDrag { }
        .onMagnify { scale = scale * (1.0 + magnification); log = log + [ended] }
        .onRotate { angle = angle + degrees }
        """)
        XCTAssertNotNil(page.pointer([0, 130, 70, 1], window: .zero, flags: 0, time: 0))
        XCTAssertNotNil(page.pointer([16, 350, 250, false, 1, 1], window: .zero, flags: 0, time: 1))
        XCTAssertNotNil(page.pointer([16, 350, 250, false, 8, 0], window: .zero, flags: 0, time: 2))
        XCTAssertNotNil(page.pointer([16, 350, 250, true, 1, 30], window: .zero, flags: 0, time: 3))
        XCTAssertNotNil(page.pointer([16, 350, 250, true, 16, -10], window: .zero, flags: 0, time: 4))
        XCTAssertEqual(page.value(of: "scale")?.asDouble, 2)
        XCTAssertEqual(page.value(of: "angle")?.asDouble, 20)
        XCTAssertEqual(page.value(of: "log"), [false, true])
        XCTAssertNotNil(page.pointer([1, 130, 70, .null, false, 1], window: .zero, flags: 0, time: 5))
        XCTAssertNotNil(page.pointer([16, 350, 250, false, 1, 1], window: .zero, flags: 0, time: 6))
        XCTAssertEqual(page.value(of: "scale")?.asDouble, 2)
    }

    func testCancellingEndsAnUnfinishedPinchAndRotationOnce() throws {
        let page = try surface("""
        .onMagnify { log = log + [[magnification, ended, x, y, cancelled]] }
        .onRotate { log = log + [[degrees, ended, x, y, cancelled]] }
        """)
        XCTAssertNotNil(page.pointer([16, 130, 70, false, 1, 1], window: .zero, flags: 0, time: 0))
        XCTAssertNotNil(page.pointer([16, 130, 70, true, 1, 30], window: .zero, flags: 0, time: 1))
        for time in [2.0, 3.0] {
            for rotate in [false, true] {
                XCTAssertNotNil(page.pointer([16, 130, 70, .bool(rotate), 16, 0], window: .zero, flags: 0, time: time))
            }
        }
        XCTAssertEqual(page.value(of: "log"), [
            [1.0, false, 30.0, 20.0, false],
            [30.0, false, 30.0, 20.0, false],
            [0.0, true, 30.0, 20.0, true],
            [0.0, true, 30.0, 20.0, true],
        ])
    }

    func testAPinchThatBeganOutsideDoesNotAcquireATarget() throws {
        let page = try surface(".onDrag { }.onMagnify { scale = scale * (1.0 + magnification) }")
        XCTAssertNotNil(page.pointer([16, 350, 250, false, 1, 1], window: .zero, flags: 0, time: 0))
        XCTAssertNotNil(page.pointer([16, 130, 70, false, 4, 1], window: .zero, flags: 0, time: 1))
        XCTAssertNotNil(page.pointer([16, 130, 70, false, 8, 0], window: .zero, flags: 0, time: 2))
        XCTAssertEqual(page.value(of: "scale")?.asDouble, 1)
        XCTAssertNotNil(page.pointer([16, 130, 70, false, 1, 1], window: .zero, flags: 0, time: 3))
        XCTAssertEqual(page.value(of: "scale")?.asDouble, 2)
    }

    func testASurfaceYieldsToTheControlsAboveIt() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state log = []
        state wheels = 0
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 400, height: 300)
                .onDrag { log = log + ["drag"] }
                .onPress { log = log + [pressed] }
                .onScroll { wheels += 1 }
                .yieldsToControls(true)
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50).onTap { }
            ScrollView { Rect().frame(width: 80, height: 400) }.frame(width: 80, height: 100).margin(leading: 250, top: 50)
        }
        """), measurer: ZeroTextMeasurer())
        XCTAssertTrue(session.runtime.render([400, 300, 0, 1, 1, 0, .null, 1], []))
        let page = session.runtime
        for x in [130, 280] {
            XCTAssertNotNil(page.pointer([0, .int(x), 70, 1], window: .zero, flags: 0, time: 0))
            XCTAssertNotNil(page.pointer([6, .int(x + 10), 70, 3], window: .zero, flags: 0, time: 1))
            XCTAssertNotNil(page.pointer([1, .int(x + 10), 70, .null, false, 1], window: .zero, flags: 0, time: 2))
            XCTAssertEqual(page.value(of: "log"), [])
            XCTAssertNotNil(page.pointer([3, .int(x), 70, 0, -10, 0, 0, true, 0, false], window: .zero, flags: 0, time: 3))
            XCTAssertEqual(page.value(of: "wheels"), 1)
        }
        XCTAssertNotNil(page.pointer([0, 350, 250, 1], window: .zero, flags: 0, time: 4))
        XCTAssertNotNil(page.pointer([1, 350, 250, .null, false, 1], window: .zero, flags: 0, time: 5))
        XCTAssertEqual(page.value(of: "log"), [true, false])
    }

    func testDetachedBusyDisabledAndPostCancelGesturesStop() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state shown = true
        state locked = false
        state log = []
        ZStack(alignment: .topLeading) {
            if shown {
                Rect().frame(width: 100, height: 100).busy(locked).disabled(locked)
                    .onPress { log = log + ["p"] }
                    .onDrag { log = log + ["d"] }
                    .onMagnify { log = log + ["m"] }
                    .onScroll { log = log + ["s"] }
            }
            Rect().frame(width: 100, height: 100).margin(leading: 120).onMagnify { log = log + ["other"] }
        }
        """), measurer: ZeroTextMeasurer())
        XCTAssertTrue(session.runtime.render([400, 300, 0, 1, 1, 0, .null, 1], []))
        let page = session.runtime
        XCTAssertNotNil(page.pointer([0, 50, 50, 1], window: .zero, flags: 0, time: 0))
        XCTAssertNotNil(page.pointer([6, 70, 50, 3], window: .zero, flags: 0, time: 1))
        page.set("locked", true)
        XCTAssertTrue(session.runtime.render([400, 300, 0, 1, 1, 0, .null, 1], []))
        XCTAssertNotNil(page.pointer([3, 50, 50, 0, -10, 0, 0, true, 0, false], window: .zero, flags: 0, time: 2))
        for phase in [1, 16, 4] {
            XCTAssertNotNil(page.pointer([16, 150, 50, false, .int(phase), 0.1], window: .zero, flags: 0, time: 3))
        }
        page.set("shown", false)
        XCTAssertTrue(session.runtime.render([400, 300, 0, 1, 1, 0, .null, 1], []))
        XCTAssertNotNil(page.pointer([6, 80, 50, 3], window: .zero, flags: 0, time: 4))
        XCTAssertNotNil(page.pointer([1, 80, 50, .null, false, 1], window: .zero, flags: 0, time: 5))
        XCTAssertEqual(page.value(of: "log"), ["p", "d", "other", "other"])
    }
}
