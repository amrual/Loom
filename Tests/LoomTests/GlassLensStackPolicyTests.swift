import LoomCoreAnimation
import LoomGeometry
import XCTest

final class GlassLensStackPolicyTests: XCTestCase {
    private typealias Stack = LoomGlassLensStackPolicy

    func testFilterBindingsAndEffectDefaults() {
        let bindings = [Stack.backdrop, Stack.background, Stack.foreground]
        XCTAssertEqual(bindings.map { $0.field }, ["lensBackdropField", "lensBackgroundField", "lensForegroundField"])
        XCTAssertEqual(Stack.highlightName, "lensHighlight")
        XCTAssertEqual(Stack.shadowOffset, CGSize(width: 0, height: 7))
        XCTAssertEqual(Stack.highlightInputs, ["inputColorMatrix", "inputClamp"])
        XCTAssertEqual(Stack.inputClamp, 1)
        XCTAssertEqual(Stack.displacementInputs, ["inputAmount", "inputSourceSublayerName"])
        XCTAssertEqual(Stack.initialAmount, 0)
        XCTAssertEqual(Dictionary(uniqueKeysWithValues: Stack.displacementDefaults), ["curvature": 1, "angle": 0, "maskOffset": 0])
        XCTAssertEqual(Dictionary(uniqueKeysWithValues: Stack.outputDefaults(renderOutset: 17)), ["minimum": -10000, "maximum": 17])
    }

    func testOrderedFilterAndFieldUpdates() {
        let layout = LoomGlassLensLayout(frame: CGRect(x: 4, y: 6, width: 80, height: 38), progress: 0.25,
                                         canvasSize: CGSize(width: 220, height: 170), scale: 2, renderOutset: 17)
        let updates = Stack.apply(layout: layout)
        XCTAssertEqual(updates.map { $0.target }, [.backdrop, .backdropField, .background, .background, .background,
                                                   .foreground, .foreground, .foreground])
        XCTAssertEqual(updates.map { $0.keyPath }, [
            "filters.lensBackdrop.inputAmount", "effect.height",
            "filters.lensBackground.inputInnerRefractionAmount", "filters.lensBackground.inputInnerRefractionHeight",
            "filters.lensBackground.inputShadowAmount",
            "filters.lensForeground.inputAberrationAmount", "filters.lensForeground.inputAberrationOffset",
            "filters.lensForeground.inputEdgeStart"
        ])
        XCTAssertEqual(updates.map { $0.value }, [
            layout.backdropDisplacement, layout.backdropEffectHeight, layout.innerRefractionAmount,
            layout.innerRefractionHeight, layout.shadowAmount,
            layout.aberrationAmount, layout.aberrationOffset, layout.edgeStart
        ])
    }
}
