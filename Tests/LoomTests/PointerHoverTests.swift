import LoomCompiler
import LoomCore
import XCTest

final class PointerHoverTests: XCTestCase {
    private func elements(_ root: Element) -> [Element] {
        var found: [Element] = []
        root.forEachDescendant { if !$0.style.id.isEmpty { found.append($0) } }
        return found
    }

    func testColorHoverSkipsDisabledTakesFirstAndDropsBusy() throws {
        let session = try runtime("""
        VStack {
            Rect().id("off").disabled(true).hoverColor(.highlight)
            Rect().id("feedback")
            Rect().id("under").hoverColor(.highlight)
        }
        """)
        let views = elements(session.root)
        func pick(_ questions: LoomHoverTargets.Questions, busy: String? = nil) -> String? {
            var found = LoomHoverTargets(questions)
            for (i, e) in views.enumerated() where !found.isComplete {
                found.take(e, at: CGPoint(x: i, y: 0), hasFeedback: { $0.style.id == "feedback" })
            }
            found.drop { $0.style.id == busy }
            return found.color?.element.style.id
        }
        XCTAssertTrue(LoomHoverTargets().isComplete)
        XCTAssertEqual(pick(.init(in: session, color: false, content: false, segments: false)), nil)
        XCTAssertEqual(pick(.init(in: session, color: true, content: false, segments: false).subtracting(.action)), "feedback")
        XCTAssertNil(pick(.color, busy: "feedback"))
    }

    func testTheShapeOverTextFollowsItsOrder() {
        func shape(_ concealed: Bool, _ action: String?, _ link: Bool, _ field: Bool, _ selectable: Bool) -> String? {
            LoomPointerShape.overText(isConcealed: concealed, action: action, isLink: link, isField: field, isSelectable: selectable)
        }
        XCTAssertEqual(shape(true, "crosshair", true, true, true), "pointingHand")
        XCTAssertEqual(shape(false, "crosshair", true, true, true), "crosshair")
        XCTAssertEqual(shape(false, "unknown", true, true, true), "pointingHand")
        XCTAssertEqual(LoomPointerShape.textAction("iBeam"), "iBeam")
        XCTAssertEqual(LoomPointerShape.textAction("unknown"), "pointingHand")
        XCTAssertNil(LoomPointerShape.textAction(nil))
        XCTAssertEqual(shape(false, nil, true, true, true), "pointingHand")
        XCTAssertEqual(shape(false, nil, false, true, false), "iBeam")
        XCTAssertEqual(shape(false, nil, false, false, true), "iBeam")
        XCTAssertNil(shape(false, nil, false, false, false))
    }

    func testAViewShowsItsOwnShapeAStepAndAButtonAHand() throws {
        let runtime = try runtime("""
        VStack {
            Rect().id("shape").cursor("crosshair").disabled(true)
            StepSlider(value: 0, steps: ["a", "b"]).id("steps").onChange { emit("s") }
            StepSlider(value: 0, steps: ["a", "b"]).id("off").onChange { emit("s") }.disabled(true)
            Button { Rect() }.id("button")
            Rect().id("tap").onTap { emit("t") }
            Rect().id("silent").onTap { emit("t") }.accessibilityRole("none")
            Button { Rect() }.id("offbutton").disabled(true)
            Rect().id("rest")
        }
        """)
        let views = elements(runtime.root)
        func names(_ buttons: Bool, _ step: Bool) -> [String] {
            views.filter { LoomPointerShape.belongs(to: $0, pointsAtButtons: buttons) { $0.isInteractive } }
                .map { "\($0.style.id) \(LoomPointerShape.name(of: $0, isOverStep: step) ?? "nil")" }
        }
        XCTAssertEqual(names(false, true), ["shape crosshair", "steps pointingHand"])
        XCTAssertEqual(names(true, false), ["shape crosshair", "steps nil", "button pointingHand", "tap pointingHand"])
    }
}
