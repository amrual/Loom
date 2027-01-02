import CLoomMacDisplay
import Foundation
import LoomCore

extension LoomPlugins {
    package typealias SceneModel = (String, @escaping (Data?) -> Void) -> Void
    package static var sceneModel: SceneModel?
}

extension LoomMacPageView {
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
        var t = CATransform3DIdentity
        if offsetX != 0 || offsetY != 0 { t = CATransform3DTranslate(t, offsetX, offsetY, 0) }
        if sx != 1 || sy != 1 { t = CATransform3DScale(t, sx, sy, 1) }
        if rotation != 0 { t = CATransform3DRotate(t, rotation * .pi / 180, 0, 0, 1) }
        if let r = rotation3D { t = CATransform3DConcat(r, t) }
        if let m = matrix { t = CATransform3DConcat(m, t) }
        return t
    }
}
