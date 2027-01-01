@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class PressDimmingTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }

    func testAViewAnswersAPressLikeInLoomUI() throws {
        final class Layer {}
        for modifiers in ["", ".pressOpacity(0.3)", ".pressOpacity(1)", ".hoverColor(.highlight)", ".pressColor(.highlight)", ".ripple(.track)", ".glass(radius: 8)", ".disabled(true)",
                          ".glass(radius: 8, interactive: true)", ".glass(radius: 8, interactive: true).pressScale(0.9)", ".pressScale(0.9)", ".pressScale(1.1).pressOpacity(1)", ".pressScale(0.9).pressColor(.highlight)", ".glass(radius: 8).pressScale(0.9)"] {
            let runtime = LoomTestPage(document: try LoomCompiler.compile("ZStack { Rect()\(modifiers).onTap {}.id(\"view\") }"))
            var found: Element?
            runtime.root.forEachDescendant { if $0.style.id == "view" { found = $0 } }
            let e = try XCTUnwrap(found, modifiers), layer = Layer()
            e.renderObject = layer
            let answer: LoomPressAnswer<Layer> = LoomPressFeedback.answer(to: e, pressed: true, recolored: LoomPressFeedback.recolors(e, byDefault: false),
                                                                          hasDefaultFeedback: false, allowsScaling: true, host: nil)
            var expected = (scales: false, dims: false)
            switch answer {
            case .none: break
            case .scaleHost, .scale: expected.scales = true
            case .dim: expected.dims = true
            }
            XCTAssertEqual(LoomPressFeedback.scalesActive(e), expected.scales, modifiers)
        }
    }
}
