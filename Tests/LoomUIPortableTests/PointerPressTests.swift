import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class PointerPressTests: XCTestCase {
    private func page(_ modifiers: String) throws -> LoomRustSession {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state holds = 0
        Rect().frame(width: 80, height: 80).id("held")\(modifiers)
        """), measurer: ZeroTextMeasurer())
        XCTAssertTrue(session.runtime.render([80, 80, 0, 1, 1, 0, .null, 1], []))
        return session.runtime
    }

    func testAViewWithAHandlerAsksToBeHeld() throws {
        for (modifier, delay) in [(".onLongPress { holds += 1 }", LoomPointerPress.holdDelay),
                                  (".onLongPress(delay: 0.1) { holds += 1 }", 0.1),
                                  (".onLongPress(delay: 0.8) { holds += 1 }", 0.8)] {
            let held = try page(modifier)
            let reply = try XCTUnwrap(held.pointer([0, 40, 60, 1], window: .zero, flags: 0, time: 0))
            XCTAssertEqual(reply.hold, delay, accuracy: 0.0001)
        }
    }

    func testTheHoldRunsOnce() throws {
        let held = try page(".onLongPress { holds += 1 }")
        XCTAssertNotNil(held.pointer([0, 40, 60, 1], window: .zero, flags: 0, time: 0))
        XCTAssertEqual(held.value(of: "holds"), 0)
        for time in [1.0, 2.0] {
            XCTAssertNotNil(held.pointer([12, 40, 60, true], window: .zero, flags: 0, time: time))
            XCTAssertEqual(held.value(of: "holds"), 1)
        }
    }

    func testABusyDisabledOrPlainViewIsNotHeld() throws {
        for modifier in [".onLongPress { holds += 1 }.busy(true)", ".onLongPress { holds += 1 }.disabled(true)", ".onTap {}"] {
            let held = try page(modifier)
            let reply = try XCTUnwrap(held.pointer([0, 40, 60, 1], window: .zero, flags: 0, time: 0))
            XCTAssertLessThan(reply.hold, 0, modifier)
            XCTAssertNotNil(held.pointer([12, 40, 60, true], window: .zero, flags: 0, time: 1))
            XCTAssertEqual(held.value(of: "holds"), 0, modifier)
        }
    }

    func testAPressThatBecameADragIsNotHeld() throws {
        let held = try page(".onLongPress { holds += 1 }")
        let element = try XCTUnwrap(held.root.descendant(id: "held") ?? held.root)
        var press = LoomPointerPress(on: element, from: CGPoint(x: 40, y: 60), checksWindowHit: false)
        XCTAssertFalse(press.checksWindowHit)
        XCTAssertNotNil(held.pointer([0, 40, 60, 1], window: .zero, flags: 0, time: 0))
        for x in [49, 50, 40] {
            press.move(to: CGPoint(x: x, y: 60), threshold: 10)
            XCTAssertEqual(press.isDrag, x != 49)
            XCTAssertNotNil(held.pointer([6, .int(x), 60, 10], window: .zero, flags: 0, time: 0.1))
        }
        XCTAssertNotNil(held.pointer([12, 40, 60, true], window: .zero, flags: 0, time: 1))
        XCTAssertEqual(held.value(of: "holds"), 0)
    }

    func testAPressRemembersHowItStarted() throws {
        for opening in [false, true] {
            let held = try page(".onTap { holds += 1 }" + (opening ? ".tapOnPress()" : ""))
            let element = try XCTUnwrap(held.root.descendant(id: "held") ?? held.root)
            XCTAssertEqual(LoomPointerPress(on: element, from: .zero, checksWindowHit: opening).checksWindowHit, opening)
            XCTAssertNotNil(held.pointer([0, 40, 60, 1], window: .zero, flags: 0, time: 0))
            XCTAssertEqual(held.value(of: "holds")?.asInt, opening ? 1 : 0)
            XCTAssertNotNil(held.pointer([1, 40, 60, .null, false, 1], window: .zero, flags: 0, time: 1))
            XCTAssertEqual(held.value(of: "holds"), 1)
        }
    }

    func testHoldActivationAndKeyboardScrollRules() throws {
        let doc = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("VStack { Segments(titles: [\"A\", \"B\"], selected: 0).onLongPress {}.id(\"seg\"); Button(\"Go\") {}.disabled(true).id(\"btn\"); HStack {}.disabled(true).onTap {}.id(\"row\"); ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 100).hidden(true).id(\"hidden\"); ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 100).id(\"shown\") }"), trust: .untrusted))
        _ = doc.flush()
        LoomHostLayout(measurer: ZeroTextMeasurer()).placePage(doc, in: CGSize(width: 200, height: 300))
        let seg = try XCTUnwrap(doc.root.descendant(id: "seg")), btn = try XCTUnwrap(doc.root.descendant(id: "btn")), row = try XCTUnwrap(doc.root.descendant(id: "row"))
        XCTAssertFalse(LoomPointerPress.takesHold(seg))
        let point = seg.frame.origin
        let reply = try XCTUnwrap(doc.pointer([0, .double(point.x + 1), .double(point.y + 1), 1], window: .zero, flags: 0, time: 0))
        XCTAssertLessThan(reply.hold, 0)
        XCTAssertFalse(LoomPointerPress.canActivate(btn, isBusy: false))
        XCTAssertFalse(LoomPointerPress.canActivate(row, isBusy: true))
        XCTAssertTrue(LoomPointerPress.canActivate(row, isBusy: false))
        XCTAssertTrue(LoomFocusTraversal.firstScroll(in: doc.root) === doc.root.descendant(id: "shown"))
    }
}
