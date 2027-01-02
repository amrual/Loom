import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class HitTargetsTests: XCTestCase {
    private func element(_ source: String) throws -> Element {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("state v = 0.5\nstate on = false\nstate pick = 0\nVStack { \(source) }"), trust: .app)
        return try XCTUnwrap(runtime.root.children.first)
    }

    private func reacts(_ source: String, native: Set<NodeKind> = []) throws -> Bool {
        try element(source).isInteractive(nativeKinds: native)
    }

    func testControlsOfTheSystemHandleTheirOwnClicks() throws {
        let slider = "StepSlider(value: pick, steps: [\"a\", \"b\"]).onChange { pick = newValue }"
        XCTAssertFalse(try reacts(slider, native: [.stepSlider]))
        XCTAssertTrue(try reacts(slider, native: [.toggle, .segments]))
        XCTAssertTrue(try reacts("Segments(titles: [\"a\", \"b\"], selected: 0)"))
        XCTAssertFalse(try reacts("Segments(titles: [\"a\", \"b\"], selected: 0)", native: [.segments]))
        XCTAssertFalse(try reacts("Segments(titles: [\"a\", \"b\"], selected: 0).disabled(true)"))
        XCTAssertFalse(try reacts("Toggle(value: on)"))
        XCTAssertTrue(try reacts("Toggle(value: on).onChange { on = newValue }"))
        XCTAssertFalse(try reacts("Toggle(value: on).onChange { on = newValue }", native: [.toggle]))
        XCTAssertTrue(try reacts("Toggle($on)", native: [.toggle]))
        XCTAssertTrue(try reacts("Toggle(value: on).onTap { on = true }", native: [.toggle]))
    }

    func testTheKindsOfTheSystemAreReadOnlyForTheirControls() throws {
        var reads = 0
        func kinds() -> Set<NodeKind> { reads += 1; return [] }
        XCTAssertTrue(try element("Rect().onTap { on = true }").isInteractive(nativeKinds: kinds()))
        XCTAssertTrue(try element("Slider(value: $v)").isInteractive(nativeKinds: kinds()))
        XCTAssertEqual(reads, 0)
        XCTAssertTrue(try element("Segments(titles: [\"a\"], selected: 0)").isInteractive(nativeKinds: kinds()))
        XCTAssertEqual(reads, 1)
    }
}
