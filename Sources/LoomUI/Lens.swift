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

final class LoomLensSurface {
    fileprivate let layers: LoomGlassLensLayerStack
    var backdrop: CALayer { layers.backdrop }
    var surface: CALayer { layers.surface }

    private static func highlightMatrixValue() -> NSValue {
        let matrix = LoomLensLayoutPlan.highlightMatrix
        return NSValue(bytes: matrix, objCType: "{CAColorMatrix=ffffffffffffffffffff}")
    }

    init?(runtime: LoomLensRuntime) {
        guard let layers = LoomGlassLensLayerStack(
            makeLayer: runtime.layer,
            makeEffect: runtime.effect,
            makeFilter: runtime.makeFilter,
            hasSetter: LoomLensRuntime.hasSetter,
            highlightMatrix: Self.highlightMatrixValue,
            white: CGColor(red: 1, green: 1, blue: 1, alpha: 1),
            clear: CGColor(red: 0, green: 0, blue: 0, alpha: 0),
            black: CGColor(red: 0, green: 0, blue: 0, alpha: 1)
        ) else { return nil }
        self.layers = layers
    }

    func remove() {
        backdrop.removeFromSuperlayer()
        surface.removeFromSuperlayer()
    }
}

final class LoomThumbLenses {
    private(set) var mounted: [ObjectIdentifier: (host: CALayer, lens: LoomLensLayers)] = [:]

    func show(on display: LoomMacDisplay) {
        display.thumbLens = { [weak self] host, frame, progress, scale, flags, bounds, _, _ in
            let key = ObjectIdentifier(host)
            guard let self, let lens = mounted[key]?.lens ?? LoomLensLayers.make(in: host) else { return }
            mounted[key] = (host, lens)
            lens.layoutHost(host.bounds)
            lens.update(LoomLensPlan(flags: flags, frame: frame, progress: progress, scale: scale, renderBounds: bounds))
        }
    }

    func drop(all: Bool) {
        for (key, raised) in mounted where all || raised.host.superlayer == nil {
            var lens: LoomLensLayers? = raised.lens
            LoomLensLayers.unmount(&lens)
            mounted[key] = nil
        }
    }
}

final class LoomLensLayers {
    let root = LoomLensLayers.plain()
    private let backdropHost = LoomLensLayers.plain()
    private let surfaceHost = LoomLensLayers.plain()
    private let runtime: LoomLensRuntime
    private var stage = LoomLensStage()
    private(set) var surface: LoomLensSurface?

    static func plain() -> CALayer {
        let l = CALayer()
        l.anchorPoint = .zero
        l.masksToBounds = false
        l.delegate = LoomActionlessDelegate.shared
        return l
    }

    static var available: Bool { LoomLensRuntime.shared != nil }

    static func make(in host: CALayer? = nil) -> LoomLensLayers? {
        let lens = LoomLensRuntime.shared.map { LoomLensLayers(runtime: $0) }
        if let lens, let host {
            host.addSublayer(lens.root)
            lens.layoutHost(host.bounds)
        }
        return lens
    }

    static func unmount(_ lens: inout LoomLensLayers?) {
        lens?.reset()
        lens?.root.removeFromSuperlayer()
        lens = nil
    }

    init(runtime: LoomLensRuntime) {
        self.runtime = runtime
        root.addSublayer(backdropHost)
        root.addSublayer(surfaceHost)
    }

    deinit {
        surface?.remove()
    }

    var hasSurface: Bool { surface != nil }
    var currentFrame: CGRect? { stage.state?.frame }
    var currentProgress: CGFloat? { stage.state?.progress }

    func layoutHost(_ bounds: CGRect) {
        LoomLayerTransaction.still { root.frame = bounds }
    }

    func update(_ plan: LoomLensPlan?) {
        guard var next = plan else {
            reset()
            return
        }
        next.canvas = root.bounds.size
        guard stage.advance(to: next) else { return }
        LoomLayerTransaction.begin(animated: false)
        for l in [backdropHost, surfaceHost] {
            l.frame = next.renderBounds
            l.bounds = next.renderBounds
        }
        if next.showsSurface, surface == nil, let surface = LoomLensSurface(runtime: runtime) {
            self.surface = surface
            backdropHost.addSublayer(surface.backdrop)
            surfaceHost.addSublayer(surface.surface)
        }
        surface?.layers.update(frame: next.frame, progress: next.progress, canvasSize: next.canvas, scale: next.scale)
        LoomLayerTransaction.commit()
        if next.closes { removeSurface() }
    }

    func reset() {
        stage.reset()
        removeSurface()
    }

    private func removeSurface() {
        LoomLayerTransaction.still {
            surface?.remove()
            surface = nil
        }
    }
}
