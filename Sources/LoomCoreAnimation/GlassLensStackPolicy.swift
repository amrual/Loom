import Foundation

package enum LoomGlassLensStackPolicy {
    package struct Binding {
        package let name: String
        package let field: String

        fileprivate init(_ name: String) {
            self.name = name
            field = name + "Field"
        }

        fileprivate func path(_ input: String) -> String { "filters.\(name).\(input)" }
    }

    package static let backdrop = Binding("lensBackdrop")
    package static let background = Binding("lensBackground")
    package static let foreground = Binding("lensForeground")
    package static let highlightName = "lensHighlight"
    package static let shadowOffset = CGSize(width: 0, height: 7)
    package static let backdropLayer = "CABackdropLayer"
    package static let fieldLayer = "CASDFLayer"
    package static let elementLayer = "CASDFElementLayer"
    package static let elementMode = "bounds"
    package static let elementOperation = "union"
    package static let displacementEffect = "CASDFGlassDisplacementEffect"
    package static let displacementDefaults = [("curvature", 1.0), ("angle", 0.0), ("maskOffset", 0.0)]
    package static let outputEffect = "CASDFOutputEffect"
    package static let highlightEffect = "CASDFKeyFillHighlightEffect"

    package static func outputDefaults(renderOutset: CGFloat) -> [(String, CGFloat)] {
        [("minimum", -10000), ("maximum", renderOutset)]
    }

    package static let backgroundFilter = "glassBackground"
    package static let foregroundFilter = "glassForeground"
    package static let highlightFilter = "vibrantColorMatrix"
    package static let highlightInputs: Set<String> = ["inputColorMatrix", "inputClamp"]
    package static let inputClamp = 1.0
    package static let displacementFilter = "displacementMap"
    package static let sourceInput = "inputSourceSublayerName"
    package static let amountInput = "inputAmount"
    package static let displacementInputs: Set<String> = [amountInput, sourceInput]
    package static let initialAmount = 0.0

    package enum Target {
        case backdrop, backdropField, background, foreground
    }

    private static let backdropAmount = backdrop.path(amountInput)
    private static let refractionAmount = background.path("inputInnerRefractionAmount")
    private static let refractionHeight = background.path("inputInnerRefractionHeight")
    private static let shadowAmount = background.path("inputShadowAmount")
    private static let aberrationAmount = foreground.path("inputAberrationAmount")
    private static let aberrationOffset = foreground.path("inputAberrationOffset")
    private static let edgeStart = foreground.path("inputEdgeStart")

    package static func apply(layout: LoomGlassLensLayout) -> [(target: Target, keyPath: String, value: CGFloat)] {
        [
            (.backdrop, backdropAmount, layout.backdropDisplacement),
            (.backdropField, "effect.height", layout.backdropEffectHeight),
            (.background, refractionAmount, layout.innerRefractionAmount),
            (.background, refractionHeight, layout.innerRefractionHeight),
            (.background, shadowAmount, layout.shadowAmount),
            (.foreground, aberrationAmount, layout.aberrationAmount),
            (.foreground, aberrationOffset, layout.aberrationOffset),
            (.foreground, edgeStart, layout.edgeStart)
        ]
    }
}
