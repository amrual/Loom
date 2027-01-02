import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry
import LoomNavigation

final class LoomLensRuntime {
    static let shared = LoomLensRuntime()

    private let layerTypes: [String: CALayer.Type]
    private let effectTypes: [String: NSObject.Type]
    private let filterClass: NSObjectProtocol
    private let filterSelector = NSSelectorFromString("filterWithName:")

    private init?() {
        guard #available(macOS 26.0, *), LoomGlassTemplates.available else { return nil }
        var layerTypes: [String: CALayer.Type] = [:]
        var effectTypes: [String: NSObject.Type] = [:]
        for name in ["CABackdropLayer", "CASDFLayer", "CASDFElementLayer"] {
            guard let type = NSClassFromString(name) as? CALayer.Type else { return nil }
            layerTypes[name] = type
        }
        for name in ["CASDFOutputEffect", "CASDFGlassDisplacementEffect", "CASDFKeyFillHighlightEffect"] {
            guard let type = NSClassFromString(name) as? NSObject.Type else { return nil }
            effectTypes[name] = type
        }
        guard let filterType = NSClassFromString("CAFilter"),
              let filterClass = filterType as AnyObject as? NSObjectProtocol,
              let factory = class_getClassMethod(filterType, filterSelector),
              Self.matches(factory, result: "@", arguments: ["@"]),
              Self.supports(filterType, setters: ["name": "@"]),
              Self.supports(layerTypes["CABackdropLayer"]!, setters: ["scale": "d"]),
              Self.supports(layerTypes["CASDFLayer"]!, setters: ["effect": "@", "smoothness": "d"]),
              Self.supports(layerTypes["CASDFElementLayer"]!, setters: ["mode": "@", "operation": "@"]),
              Self.supports(effectTypes["CASDFOutputEffect"]!, setters: ["minimum": "d", "maximum": "d"]),
              Self.supports(effectTypes["CASDFGlassDisplacementEffect"]!, setters: ["height": "d", "curvature": "d", "angle": "d", "maskOffset": "d"]),
              Self.supports(effectTypes["CASDFKeyFillHighlightEffect"]!, setters: [
                "keyColor": "^{CGColor", "fillColor": "^{CGColor", "keyHeight": "d", "fillHeight": "d",
                "keyAngle": "d", "fillAngle": "d", "keySpread": "d", "fillSpread": "d",
                "keyAmount": "d", "fillAmount": "d", "curvature": "d",
              ]) else {
            return nil
        }
        self.layerTypes = layerTypes
        self.effectTypes = effectTypes
        self.filterClass = filterClass
        guard makeFilter("glassBackground", inputs: LoomGlassLensFilterConfiguration.requiredBackgroundInputs) != nil,
              makeFilter("glassForeground", inputs: LoomGlassLensFilterConfiguration.foregroundInputs) != nil,
              makeFilter("vibrantColorMatrix", inputs: ["inputColorMatrix", "inputClamp"]) != nil,
              makeFilter("displacementMap", inputs: ["inputAmount", "inputSourceSublayerName"]) != nil else {
            return nil
        }
    }

    static func hasSetter(_ object: NSObject, key: String) -> Bool {
        object.responds(to: NSSelectorFromString(LoomLensLayoutPlan.setterSelectorName(for: key)))
    }

    private static func supports(_ type: AnyClass, setters: [String: String]) -> Bool {
        for (key, argument) in setters {
            let selector = NSSelectorFromString(LoomLensLayoutPlan.setterSelectorName(for: key))
            guard let method = class_getInstanceMethod(type, selector), matches(method, result: "v", arguments: [argument]) else { return false }
        }
        return true
    }

    private static func matches(_ method: Method, result: String, arguments: [String]) -> Bool {
        guard method_getNumberOfArguments(method) == arguments.count + 2 else { return false }
        let returnType = method_copyReturnType(method)
        defer { free(returnType) }
        guard String(cString: returnType).hasPrefix(result) else { return false }
        for (index, expected) in arguments.enumerated() {
            guard let argument = method_copyArgumentType(method, UInt32(index + 2)) else { return false }
            let actual = String(cString: argument)
            free(argument)
            guard actual.hasPrefix(expected) else { return false }
        }
        return true
    }

    func layer(_ name: String) -> CALayer {
        let layer = layerTypes[name]!.init()
        layer.anchorPoint = .zero
        layer.masksToBounds = false
        return layer
    }

    func effect(_ name: String) -> NSObject {
        effectTypes[name]!.init()
    }

    func makeFilter(_ name: String, inputs: Set<String>) -> NSObject? {
        guard let filter = filterClass.perform(filterSelector, with: name)?.takeUnretainedValue() as? NSObject,
              filter.responds(to: NSSelectorFromString("inputKeys")),
              let keys = filter.value(forKey: "inputKeys") as? [String], inputs.isSubset(of: Set(keys)) else {
            return nil
        }
        return filter
    }
}

public enum LoomControlLens {
    public static var enabled: () -> Bool = { !LoomPlatformView.input.reducesTransparency }
}

final class LoomLensLayers {
    let root = LoomLensLayers.plain()
    private let backdropHost = LoomLensLayers.plain()
    private let surfaceHost = LoomLensLayers.plain()
    private(set) var surface: LoomGlassLensLayerStack?

    static func plain() -> CALayer {
        let l = CALayer()
        l.anchorPoint = .zero
        l.masksToBounds = false
        l.delegate = LoomActionlessDelegate.shared
        return l
    }

    static var available: Bool { LoomLensRuntime.shared != nil }

    private init(host: CALayer) {
        root.addSublayer(backdropHost)
        root.addSublayer(surfaceHost)
        host.addSublayer(root)
    }

    static func show(on display: LoomMacDisplay) {
        display.thumbLens = { host, kept, frame, progress, scale, flags, bounds in
            guard let runtime = LoomLensRuntime.shared else { return nil }
            let lens = kept as? LoomLensLayers ?? LoomLensLayers(host: host)
            lens.root.frame = host.bounds
            if flags & 1 != 0 {
                for layer in [lens.backdropHost, lens.surfaceHost] {
                    layer.frame = bounds
                    layer.bounds = bounds
                }
                if flags & 2 != 0, lens.surface == nil, let stack = runtime.makeStack() {
                    lens.surface = stack
                    lens.backdropHost.addSublayer(stack.backdrop)
                    lens.surfaceHost.addSublayer(stack.surface)
                }
                lens.surface?.update(frame: frame, progress: progress, canvasSize: host.bounds.size, scale: scale)
            }
            if flags & 1 == 0 || flags & 4 != 0 {
                lens.surface?.backdrop.removeFromSuperlayer()
                lens.surface?.surface.removeFromSuperlayer()
                lens.surface = nil
            }
            return lens
        }
    }
}

extension LoomLensRuntime {
    func makeStack() -> LoomGlassLensLayerStack? {
        LoomGlassLensLayerStack(
            makeLayer: layer,
            makeEffect: effect,
            makeFilter: makeFilter,
            hasSetter: Self.hasSetter,
            highlightMatrix: Self.highlightMatrixValue,
            white: CGColor(red: 1, green: 1, blue: 1, alpha: 1),
            clear: CGColor(red: 0, green: 0, blue: 0, alpha: 0),
            black: CGColor(red: 0, green: 0, blue: 0, alpha: 1)
        )
    }

    private static func highlightMatrixValue() -> NSValue {
        let matrix = LoomLensLayoutPlan.highlightMatrix
        return NSValue(bytes: matrix, objCType: "{CAColorMatrix=ffffffffffffffffffff}")
    }
}
