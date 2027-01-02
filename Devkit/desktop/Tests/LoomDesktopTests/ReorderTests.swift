@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class ReorderTests: ScreenTestCase {
    override var holdsClock: Bool { true }

    private static let list = """
    state rows = ["a", "b", "c", "d"]
    state fixed = ""
    state busy = false
    VStack(spacing: 0) {
        for row in rows key row {
            Rect().frame(width: 200, height: 40).id(row).moveDisabled(row == fixed).onTap { emit("tap", row) }
        }.onMove { emit("move", from, to) }
        Spacer()
    }.busy(busy)
    """

    private func settle(_ screen: Screen) {
        time += 1
        screen.frame(size, scale: 1, time: time)
    }

    private func ids(_ screen: Screen, _ points: [CGPoint]) -> String {
        points.map { screen.hit($0) { !$0.style.id.isEmpty }?.element.style.id ?? "-" }.joined()
    }

    func testChipsKeepTheirWidthsWhenAnActionMovesThem() throws {
        let screen = try open("""
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                for chip in [["id": "a", "width": 30], ["id": "b", "width": 60], ["id": "c", "width": 90]] key chip.id {
                    Rect().frame(width: chip.width, height: 40).id(chip.id)
                }.onMove { emit("move", from, to) }
            }
            Spacer()
        }.frame(width: 200)
        """)
        let points = [10, 55, 65, 85, 95, 175].map { CGPoint(x: $0, y: 20) }
        XCTAssertEqual(ids(screen, points), "abbbcc")
        let chip = try XCTUnwrap(screen.hit(points[0]) { $0.style.id == "a" }?.element)
        XCTAssertNil(screen.move(chip, to: 1))
        settle(screen)
        XCTAssertEqual(events, ["move 0 1"])
        XCTAssertEqual(ids(screen, points), "bbaacc")
        XCTAssertNil(screen.move(chip, to: 2))
        settle(screen)
        XCTAssertEqual(ids(screen, points), "bbccca")
    }

    func testEscapeAfterTheHoldOfARowStaysInThePage() throws {
        hold(Desktop.leave, { XCTFail("Escape reached the window") }) { Desktop.leave = $0 }
        for way in ["wheel", "exit", "escape alone"] {
            let screen = try open(Self.list.replacingOccurrences(of: ".onMove {", with: ".onMove(hold: true) {"))
            hold(Desktop.screen, screen) { Desktop.screen = $0 }
            mouse(1, 100, 20, 0, 1, 0)
            screen.clock.uptime = { 0.4 }
            if way == "wheel" { scroll(100, 20, 0, -1, false) } else if way == "exit" { mouse(3, 0, 0, 0, 0, 0) }
            XCTAssertEqual(screen.isLiftingRow, way != "escape alone", way)
            key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: "escape"))), 0)
            XCTAssertFalse(screen.rustHoldsRow)
            mouse(2, 100, 20, 0, 1, 0)
        }
    }

    func testAFadingRowLeavesADragInsideAnotherRowAlone() throws {
        let screen = try open("""
        state level = 0.5
        VStack(spacing: 0) {
            for row in ["a", "b", "c", "d"] key row {
                HStack(spacing: 0) {
                    Slider(value: $level).frame(width: 100, height: 40)
                    Rect().frame(width: 100, height: 40).onDrag { emit("drag", ended) }
                }.id(row)
            }.onMove { emit("move", from, to) }
        }
        """)
        hold(Desktop.screen, screen) { Desktop.screen = $0 }
        let row = try XCTUnwrap(screen.hit(CGPoint(x: 150, y: 100)) { $0.style.id == "c" }?.element)
        let ghost = try XCTUnwrap(screen.ghost(of: row))
        mouse(1, 150, 20, 0, 1, 0)
        screen.fade(ghost, as: "c", in: screen.shownFrame(of: row).frame, duration: 0.4)
        mouse(0, 150, 100, 1, 0, 0)
        mouse(2, 150, 100, 0, 1, 0)
        settle(screen)
        XCTAssertEqual(events, ["drag false", "drag true"])
    }

    func testAPressInAChildCancelsAParentDragButKeepsItsLanding() throws {
        let window = try open("""
        VStack(spacing: 0) {
            for row in ["a", "b"] key row {
                Rect().frame(width: 200, height: 40).id(row).onLongPress { emit("hold") }
            }.onMove { emit("move", from, to) }
            Media("screen:child").frame(width: 200, height: 120)
        }
        """)
        let child = try open("Rect().fillWidth().fillHeight().onTap { emit(\"child\") }")
        window.embedded = { $0 == "screen:child" ? child : nil }
        settle(window)
        hold(Desktop.screen, window) { Desktop.screen = $0 }
        mouse(1, 100, 20, 0, 1, 0)
        mouse(1, 100, 100, 0, 1, 0)
        settle(window)
        mouse(2, 100, 100, 0, 1, 0)
        XCTAssertEqual(take(), ["child"])
        for landing in [false, true] {
            mouse(1, 100, 20, 0, 1, 0)
            mouse(0, 100, 60, 1, 0, 0)
            XCTAssertTrue(window.isLiftingRow)
            if landing { mouse(2, 100, 60, 0, 1, 0) }
            mouse(1, 100, 100, 0, 1, 0)
            XCTAssertEqual(window.rustHoldsRow, landing)
            mouse(2, 100, 100, 0, 1, 0)
            settle(window)
            XCTAssertEqual(take(), landing ? ["child", "move 0 1"] : ["child"])
        }
    }
}
