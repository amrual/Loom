import LoomCore
import LoomGeometry

public final class Look {
    let stamp: UInt32
    let palette: Int
    let hasMatrix: Bool
    let scrollPath: LoomScrollPath?

    init(_ e: Element, _ generation: Int) {
        stamp = e.styleStamp
        self.palette = generation
        hasMatrix = LoomTransform3D(e) != nil
        scrollPath = LoomScrollPath(e)
    }

    static func opacity(_ e: Element) -> Double { Double(e.style.opacity) * (e.kind == .segments && e.style.disabled ? Double(LoomSegmentsInks.disabledOpacity) : 1) }

    static func draws(_ kind: NodeKind) -> Bool {
        switch kind {
        case .vstack, .hstack, .zstack, .spacer, .button, .scroll, .hscroll, .list, .hlist, .grid, .wrap, .fits, .rect, .circle, .conditional, .forEach, .group, .bind: return false
        default: return true
        }
    }
}
