import CLoomBridge
import Foundation
import LoomCore

public struct LoomPageMetrics: Equatable {
    public var keepLeft: CGFloat, keepIn: Bool, insetLeft: CGFloat, fullSlide: Bool, opaque: Bool
    package var route: LoomRouteInput { .init(keep: keepLeft, inset: insetLeft, full: fullSlide) }

    public init(keepLeft: CGFloat = 0, keepIn: Bool = false, insetLeft: CGFloat = 0, fullSlide: Bool = false, opaque: Bool = true) {
        (self.keepLeft, self.keepIn, self.insetLeft, self.fullSlide, self.opaque) = (keepLeft, keepIn, insetLeft, fullSlide, opaque)
    }
}

public struct LoomPage<View> {
    public let view: View, backdrop: View
    public var metrics: LoomPageMetrics
    public var opaque: Bool { metrics.opaque }

    public init(view: View, backdrop: View, opaque: Bool) {
        (self.view, self.backdrop, metrics) = (view, backdrop, LoomPageMetrics(opaque: opaque))
    }
}

extension LoomPage where View: LoomHost {
    var hosted: LoomPage<LoomHost> {
        var page = LoomPage<LoomHost>(view: view, backdrop: backdrop, opaque: opaque)
        page.metrics = metrics
        return page
    }
}

public struct LoomStageGeometry: Equatable {
    public var width: CGFloat, exitX: CGFloat, slotLeading: CGFloat, slotTrailing: CGFloat
    package var input: LoomStageInput { .init(width: width, exitX: exitX, leading: slotLeading, trailing: slotTrailing, depth: NavigationLayout.depth) }

    public init(width: CGFloat, exitX: CGFloat? = nil, slotLeading: CGFloat = 0, slotTrailing: CGFloat = 0) {
        (self.width, self.exitX, self.slotLeading, self.slotTrailing) = (width, exitX ?? width, slotLeading, slotTrailing)
    }
}
