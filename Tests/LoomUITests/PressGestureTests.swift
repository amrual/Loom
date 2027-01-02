import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class PressGestureTests: LoomUITestCase {
    private func makeView() throws -> LoomMacPageView {
        return shown(try openPage("""
        state downs = 0
        state ups = 0
        state lastX = -1.0
        state lastY = -1.0
        state taps = 0
        state drags = 0
        state longs = 0
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50)
                .onPress {
                    if pressed { downs += 1 } else { ups += 1 }
                    lastX = x
                    lastY = y
                }
                .onTap { taps += 1 }
                .onDrag { drags += 1 }
                .onLongPress { longs += 1 }
                .id("target")
            Rect().frame(width: 80, height: 60).margin(leading: 250, top: 50).onTap { taps += 10 }.id("plain")
        }
        """, width: 400, height: 300, encoded: true))
    }

    private func value(_ view: LoomMacPageView, _ name: String) -> Double {
        view.runtime.value(of: name)?.asDouble ?? -1
    }

    private func press(_ control: String, under cover: String, x: CGFloat, inScroll: Bool = false) throws -> (view: LoomMacPageView, isFocused: Bool) {
        let stack = """
        ZStack {
            \(control).frame(width: 200, height: 100)
            Rect().fill("#336699").frame(width: 200, height: 100).onTap { taps += 1 }\(cover)
        }
        """
        let view = try openPage("""
        state text = ""
        state taps = 0
        state changes = 0
        \(inScroll ? "ScrollView { \(stack) }" : stack)
        """, width: 200, height: 100)
        let window = makeWindow(frame: view.frame, style: [.titled])
        let content = NSView(frame: view.frame)
        window.contentView = content
        content.addSubview(view)
        windows.append(window)
        view.updateNow()
        let p = CGPoint(x: x, y: 50)
        XCTAssertTrue(content.hitTest(view.convert(p, to: content)) === view, control)
        view.mouseDown(with: event(view, .leftMouseDown, p))
        view.mouseUp(with: event(view, .leftMouseUp, p))
        return (view, window.firstResponder !== view && window.firstResponder !== window)
    }

    func testAViewThatIsNotRaisedLeavesThePressToTheControlUnderIt() throws {
        let controls: [(source: String, x: CGFloat)] = [("ColorPicker(color: \"#ff0000\").onChange { changes += 1 }", 60), ("TimePicker(time: [\"hours\": 9, \"minutes\": 5])", 160)]
        for (cover, inScroll) in [("", false), (".aboveNatives().hitThrough()", false), (".aboveNatives()", true)] {
            for (control, x) in controls {
                let (view, isFocused) = try press(control, under: cover, x: x, inScroll: inScroll)
                XCTAssertEqual(value(view, "taps"), 0, control + cover)
                XCTAssertTrue(isFocused || value(view, "changes") > 0, control + cover)
            }
            let (view, _) = try press("TokenField(\"To\", text: $text, tokens: [])", under: cover, x: 60, inScroll: inScroll)
            XCTAssertEqual(value(view, "taps"), 0, cover)
        }
    }

    func testALabelInAViewAboveNativesLeavesThePressToItsOwnControl() throws {
        for (control, x) in [("ColorPicker(color: \"#ff0000\").onChange { changes += 1 }", 60), ("TimePicker(time: [\"hours\": 9, \"minutes\": 5])", 160)] as [(String, CGFloat)] {
            let panel = "ZStack { \(control).frame(width: 200, height: 100); Text(\"Label\").frame(width: 200, height: 100) }.background(\"#336699\").aboveNatives()"
            let (view, isFocused) = try press(panel, under: ".hitThrough()", x: x)
            XCTAssertEqual(value(view, "taps"), 0, control)
            XCTAssertTrue(isFocused || value(view, "changes") > 0, control)
        }
    }

    func testAControlClickOpensNoPressAndDocumentsWithoutOnPressSkipTheHitTest() throws {
        let view = try makeView()
        let down = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: view.convert(CGPoint(x: 130, y: 70), to: nil), modifierFlags: [.control], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        view.mouseDown(with: down)
        XCTAssertEqual(value(view, "downs"), 0)
        let plain = try rendered("Rect().frame(width: 10, height: 10).onTap { }", width: 40, height: 40, encoded: true)
        XCTAssertFalse(plain.runtime.pressHandlers)
        let point = CGPoint(x: 5, y: 5)
        plain.pointer(0, at: point, window: point, flags: 0, [.int(1)])
        XCTAssertNil(plain.held)
    }

    func testAnActionOfAPageKnowsItsElementAndTheReleaseThatMadeIt() throws {
        let view = shown(try openPage("""
        VStack {
            Rect().frame(width: 80, height: 40).onTap { emit("press") }.tapOnPress().id("pressed")
            Rect().frame(width: 80, height: 40).onTap { emit("open") }.id("row")
        }
        """, width: 80, height: 80, encoded: true))
        XCTAssertEqual(view.isLive, true)
        var actions: [(name: String, element: String?, event: NSEvent?)] = []
        view.onEmit = { [unowned view] name, _ in actions.append((name, ["pressed", "row"].first { view.frame(ofElement: $0) == view.activeElementRect }, view.activationEvent)) }
        for y in [20.0, 60] {
            view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 40, y: y)))
            view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 40, y: y)))
        }
        XCTAssertEqual(actions.map(\.name), ["press", "open"])
        XCTAssertEqual(actions.map(\.element), ["pressed", "row"])
        XCTAssertEqual(actions.last?.event?.type, .leftMouseUp)
        XCTAssertNil(view.activationEvent)
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(view.automationKey("tab"))
        view.keyDown(with: try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: view.window?.windowNumber ?? 0, context: nil, characters: "\r", charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)))
        XCTAssertEqual(actions.count, 3)
        XCTAssertEqual(actions.last?.element, "row")
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 40, y: 60)))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 40, y: 60)))
        XCTAssertEqual(actions.count, 4)
        XCTAssertEqual(actions.last?.element, "row")
    }

    func testAnUnfinishedPressEndsWhenAnotherBeginsOrTheViewLeavesTheWindow() throws {
        let view = try makeView()
        let p = CGPoint(x: 130, y: 70)
        view.mouseDown(with: event(view, .leftMouseDown, p))
        view.mouseDown(with: event(view, .leftMouseDown, p))
        XCTAssertEqual(value(view, "downs"), 2)
        XCTAssertEqual(value(view, "ups"), 1)
        let window = try XCTUnwrap(view.window)
        window.contentView = nil
        XCTAssertEqual(value(view, "ups"), 2)
        XCTAssertEqual(value(view, "lastX"), 30)
        XCTAssertEqual(value(view, "lastY"), 20)
        window.contentView = view
        view.mouseUp(with: event(view, .leftMouseUp, p))
        XCTAssertEqual(value(view, "ups"), 2)
    }
}
