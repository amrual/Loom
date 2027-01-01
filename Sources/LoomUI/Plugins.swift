import CLoomMacDisplay
import Foundation
import LoomBridge
import LoomCore

package protocol LoomPageScene: LoomViewPlugin {
    var usesPageScene: Bool { get }
}

package protocol LoomPage2D: LoomPageScene {
    var pagePhysicsEvents: [Value] { get }
    var gameFocused: Bool { get }
}

extension LoomPlugins {
    package typealias SceneModel = (String, @escaping (Data?) -> Void) -> Void
    package static var sceneModel: SceneModel?
}

package protocol LoomSceneHost: AnyObject {
    var trust: LoomTrust { get }
    var runtime: LoomRustSession { get }
    var models: LoomModelAssetSource? { get }
    func sceneCall(_ name: String, _ args: [Value], _ action: Bool) -> Value?
}

extension LoomSceneHost {
    package var pageSceneTime: Double { runtime.handle.map { LoomRustSceneClock($0.id, false, .nan).time } ?? 0 }

    package var sceneModel: LoomPlugins.SceneModel? {
        guard runtime.document.uses(.scene3d), models != nil || LoomPlugins.sceneModel != nil else { return nil }
        return { [weak self] name, complete in
            guard let self else { return complete(nil) }
            if let models { return complete(models.modelPayloadData(named: name)) }
            guard trust == .app, let load = LoomPlugins.sceneModel else { return complete(nil) }
            load(name, complete)
        }
    }
}

extension LoomRustHandle {
    func sceneCall(_ name: String, _ args: [Value], _ action: Bool) -> Value? {
        let packet = LoomRustPacket(.list([.string(name), .list(args), .bool(action)]), compact: true)
        return Self.bytes(LoomRustSceneCall(id, packet.bytes, packet.bytes.count)).map { var reader = LoomRustReader($0); return reader.value() ?? .null }
    }
}

extension LoomMacPageView: LoomSceneHost {
    package func sceneCall(_ name: String, _ args: [Value], _ action: Bool) -> Value? {
        if action, effectBudget != nil, session.document.uses(.physics, .game), !updatePhysicsBudget() { return nil }
        let answer = session.handle?.sceneCall(name, args, action)
        if action, answer != nil { resourcesChanged() }
        return answer
    }
}

extension LoomView: LoomSceneHost {
    package func sceneCall(_ name: String, _ args: [Value], _ action: Bool) -> Value? {
        guard presentsPageScenes else { return nil }
        let result = rustPage?.sceneCall(name, args, action)
        if action, window == nil, name.hasPrefix("p2d.") { rustPage?.flushPendingSync() }
        return result ?? .null
    }
    func pluginOrSceneKey(_ event: LoomInputEvent, down: Bool) -> Bool {
        if plugins.contains(where: { down ? $0.keyDown(self, event: event) : $0.keyUp(self, event: event) }) { return true }
        return runtime.document.uses(.scene3d) && sceneKey("g3d.keys", event, down: down)
    }
    package func sceneKey(_ method: String, _ event: LoomInputEvent, down: Bool) -> Bool {
        let code = Value.int(Int(event.keyCode)), up = method == "p2d.keys" && runtime.hasHandler("keyUp")
        let key = runtime.document.handlers.first { $0.name == "key" }
        if down {
            let name = Value.string(LoomPlugins.keyName(event))
            let answer = sceneCall(method, [code, name, .bool(event.isARepeat), .bool(key != nil || up)], !event.isARepeat)
            guard answer != .null else { return false }
            let driven = answer == .bool(true)
            guard key != nil, !event.isARepeat else { return driven }
            if handleTaking("key", [name, .bool(true)], directInput: routesShortcutKeys) || driven { return true }
            _ = sceneCall(method, [code, .bool(false)], false)
            return false
        }
        guard case let .string(name)? = sceneCall(method, [code], true) else { return false }
        if up { _ = handle("keyUp", [.string(name)]) }
        if (key?.parameters ?? 0) >= 2 { _ = handle("key", [.string(name), .bool(false)]) }
        return true
    }
    package func scenePointer(_ phase: UInt32, _ point: CGPoint) -> [Value]? { rustPage?.scenePointer(phase, point) }
    @discardableResult package func updatePhysicsBudget(frame: Bool = false) -> Bool {
        let focused = (!frame && window == nil) || (plugins.first { $0 is LoomPage2D } as? LoomPage2D)?.gameFocused == true
        return runtime.setPhysicsBudget(effectBudget, focused: focused, visible: !isHiddenOrHasHiddenAncestor && (window == nil || loomIsVisible))
    }
    package var presentsPageScenes: Bool { LoomRustPage.isOn && rustPage?.hasFailed != true }
    public var contentLayer: LoomPluginLayer { content }

    func attachPlugins() {
        let source = rowPinSource
        if !plugins.isEmpty {
            for p in plugins { p.detach(self) }
            plugins = []
            composer?.stop()
            composer = nil
            hitTransforms = false
        }
        let document = runtime.document
        guard !LoomPlugins.factories.isEmpty || document.hasRowPins || document.hasScrollPaths else { return }
        if document.hasRowPins { plugins.append(LoomRowPins(view: self, source: source)) }
        if document.hasScrollPaths { plugins.append(LoomScrollPaths(view: self)) }
        for f in LoomPlugins.factories {
            if let p = f(self, document) { plugins.append(p) }
        }
        plugins = LoomPluginHostPlan.orderedByRenderOrder(plugins) { $0.renderOrder }
        let transformers = plugins.filter { $0.needs.contains(.transforms) }.sorted { $0.transformOrder < $1.transformOrder }
        let hitters = plugins.filter { $0.needs.contains(.hitMapping) }.sorted { $0.transformOrder < $1.transformOrder }
        guard !transformers.isEmpty || !hitters.isEmpty else { return }
        let c = LoomTransformComposer(host: self, transformers: transformers.map { LoomTransformSource($0) }, hitters: hitters.map { LoomTransformSource($0) })
        composer = c
        hitTransforms = !hitters.isEmpty
    }

    public func pluginMovedLayers() {
        syncNativesAfterPluginMove()
    }

    public func localTransform(_ e: Element) -> LoomPluginTransform {
        LoomPluginLayerPose.local(e, e.style, pose: true) ?? LoomPluginLayerPose.identity
    }

    public func refreshTransform(_ e: Element) {
        let t = composer?.transform(e, e.style, curve: nil).map { LoomPluginTransform($0) } ?? localTransform(e)
        LoomView.notePose(e, !LoomPluginLayerPose.isIdentity(t))
        LoomPluginLayerPose.apply(t, to: e.renderObject)
    }
}

extension LoomPluginLayerPose {
    static func local(_ e: Element, _ s: ElementStyle, pose: Bool) -> CATransform3D? {
        guard e.hasExtendedStyle || s.flipsForRightToLeft else { return nil }
        let r3 = s.rotation3D, tm = s.transform
        var rotation3D: CATransform3D?
        if case .null = r3 {} else { rotation3D = LoomRotation3D(r3).map { CATransform3D($0.transform) } }
        var matrix: CATransform3D?
        if case .null = tm {} else if e.kind != .scene3D { matrix = CATransform3D(loom: tm) }
        let offsetX = pose ? s.offsetX : 0, offsetY = pose ? s.offsetY : 0, rotation = pose ? s.rotation : 0
        let sx = s.flipsForRightToLeft ? -(s.scale * s.scaleX) : s.scale * s.scaleX, sy = s.scale * s.scaleY
        guard offsetX != 0 || offsetY != 0 || sx != 1 || sy != 1 || rotation != 0 || rotation3D != nil || matrix != nil else { return nil }
        var t = identity
        if offsetX != 0 || offsetY != 0 { t = CATransform3DTranslate(t, offsetX, offsetY, 0) }
        if sx != 1 || sy != 1 { t = CATransform3DScale(t, sx, sy, 1) }
        if rotation != 0 { t = CATransform3DRotate(t, rotation * .pi / 180, 0, 0, 1) }
        if let r = rotation3D { t = CATransform3DConcat(r, t) }
        if let m = matrix { t = CATransform3DConcat(m, t) }
        return t
    }
}

extension LoomTransformSource {
    init(_ plugin: LoomViewPlugin) {
        self.init(ownsPose: { plugin.ownsPose },
                  transform: { plugin.transform(for: $0).map { LoomTransform3D($0) } },
                  hitTransform: { plugin.hitTransform(for: $0).map { LoomTransform3D($0) } })
    }
}

extension LoomView: LoomTransformHost {
    static func localTransform(_ e: Element, _ s: ElementStyle, pose: Bool) -> LoomTransform3D? {
        LoomPluginLayerPose.local(e, s, pose: pose).map { LoomTransform3D($0) }
    }

    func setTransform(_ transform: LoomTransform3D, of e: Element) {
        LoomPluginLayerPose.apply(LoomPluginTransform(transform), to: e.renderObject)
    }
}

extension LoomView: LoomHitPoseHost {
    static func localPose(_ e: Element) -> LoomTransform3D? {
        LoomPluginLayerPose.local(e, e.style, pose: true).map(LoomTransform3D.init)
    }

    func pluginPose(_ e: Element) -> LoomTransform3D? { hitTransforms ? composer?.hitTransform(e) : nil }
}
