import Foundation
import LoomCore
import LoomCoreAnimationCA

final class LoomSurface {
    var emitter: LoomEmitterLayer?
    var glass: LoomGlass?
    var hostedGlass: LoomHostedGlassSlot?
    var baked: CALayer?
    var glassGroup: LoomHostedGlassGroupSlot?
    var material: LoomMaterial?
    var variableBlur: LoomVariableBlur?
    var displacement: LoomBackdropDisplacement?
    weak var page: LoomPageLayers?

    deinit {
        guard let page else { return }
        if let hostedGlass { page.recycleHostedGlass(hostedGlass) }
        if let glassGroup { page.recycleGlassGroup(glassGroup, reattachMembers: false) }
    }
}

extension LoomLayer {
    func surfaceIfNeeded() -> LoomSurface {
        if let s = surface { return s }
        let s = LoomSurface()
        surface = s
        return s
    }
}

enum LoomLayerOrder {
    static func reaches(_ l: CALayer, _ top: CALayer) -> Bool { l === top || l.isDescendant(of: top) }

    static func topLayers(_ e: Element) -> [CALayer] {
        var out: [CALayer] = []
        func visit(_ x: Element) {
            if let l = x.renderObject as? CALayer { out.append(l) }
            else { for c in x.children { visit(c) } }
        }
        visit(e)
        return out
    }

    static func isUnderlay(_ l: CALayer) -> Bool {
        l is LoomGradientLayer || l is LoomWallpaperLayer || l is LoomPathLayer || l is LoomGlassLayer || l is LoomGlassHostLayer || l is LoomBakedGlassLayer || l is LoomMaterialLayer || l is LoomRippleLayer || (l.superlayer as? LoomLayer)?.surface?.hostedGlass?.layer === l
    }
}
