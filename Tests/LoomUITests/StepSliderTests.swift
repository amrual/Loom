import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class StepSliderTests: StepSliderTestCase {
    private func makeView(value: Int = 1, steps: String = "[\"1h\", \"1d\", \"1w\", \"Never\"]", markers: String = "[]", extra: String = "") throws -> (LoomMacPageView, Element) {
        let source = """
        state v = \(value)
        state changes = 0
        VStack {
            StepSlider(value: v, steps: \(steps), markers: \(markers)).padding(h: 14, v: 12).fillWidth().onChange { v = newValue; changes = changes + 1 }.id("slider")\(extra)
        }.frame(width: 400)
        """
        let view = try openPage(source, width: 400, height: 200, encoded: true)
        shown(view)
        let e = try XCTUnwrap(view.element(id: "slider"))
        XCTAssertEqual(view.isLive, true)
        return (view, e)
    }

    func testVoiceOverSeesASliderThatStepsAtOnce() throws {
        let (view, e) = try makeView(value: 1, steps: "[[\"title\": \"1h\", \"label\": \"1 hour\"], [\"title\": \"1d\", \"label\": \"1 day\"], [\"title\": \"1w\", \"label\": \"1 week\"]]")
        let info = try XCTUnwrap(spokenElement(view, of: e)?.rustInfo)
        XCTAssertEqual(info.role, .slider)
        XCTAssertEqual(info.label, "1 hour \u{2013} 1 week")
        XCTAssertEqual(info.value, .text("1 day"))
        XCTAssertEqual(spokenElement(view, of: e)?.accessibilityPerformIncrement(), true)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "v"), .int(2))
        let updated = try XCTUnwrap(view.element(id: "slider"))
        XCTAssertEqual(try XCTUnwrap(spokenElement(view, of: updated)?.rustInfo).value, .text("1 week"))
        XCTAssertEqual(spokenElement(view, of: updated)?.accessibilityPerformIncrement(), false)
        XCTAssertEqual(spokenElement(view, of: updated)?.accessibilityPerformDecrement(), true)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "v"), .int(1))
    }

    func testAnExplicitAccessibilityLabelWins() throws {
        let (view, e) = try makeView(extra: ".accessibility(\"Text size\")")
        XCTAssertEqual(try XCTUnwrap(spokenElement(view, of: e)?.rustInfo).label, "Text size")
    }

    func testArrowKeysStepAFocusedSlider() throws {
        let (view, e) = try makeView(value: 1)
        XCTAssertTrue(view.automationKey("tab"))
        let right = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: view.window!.windowNumber, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: 124)!
        view.keyDown(with: right)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "v"), .int(2))
        let left = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: view.window!.windowNumber, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: 123)!
        view.keyDown(with: left)
        view.keyDown(with: left)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "v"), .int(0))
    }

    func testThePointerIsAHandOverASteps() throws {
        let (view, e) = try makeView(value: 1)
        let r = view.rect(of: e)
        var inside = view.session.handle?.observe([.string("cursor"), .double(r.minX + 256), .double(r.minY + 47), .bool(true), .bool(false), .null, .bool(false), .bool(false), .bool(false)])
        XCTAssertEqual(inside?.text(), "pointingHand")
        XCTAssertNil(view.session.handle?.observe([.string("cursor"), .double(r.minX + 200), .double(r.minY + 47), .bool(true), .bool(false), .null, .bool(false), .bool(false), .bool(false)]))
    }

    func testADisabledSliderIgnoresClicks() throws {
        let (view, e) = try makeView(value: 0, extra: ".disabled(true)")
        let frame = view.rect(of: e)
        click(view, CGPoint(x: frame.minX + 256, y: frame.minY + 47))
        RunLoop.current.run(until: Date().addingTimeInterval(0.6))
        XCTAssertEqual(view.runtime.value(of: "changes"), .int(0))
        XCTAssertEqual(view.runtime.value(of: "v"), .int(0))
        XCTAssertEqual(spokenElement(view, of: e)?.accessibilityPerformIncrement(), false)
    }
}
