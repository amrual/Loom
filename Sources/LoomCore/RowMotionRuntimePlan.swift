import Foundation
import LoomGeometry

public enum LoomRowMotionRuntimePlan {
    public static let positionKey = "tableRowResize.position"
    public static let boundsKey = "tableRowResize.bounds"
    public static let enterKey = "historyRowEnter.position"
    public static let clipKey = "historyRowClip"
    public static let innerKey = "tableRowResize.inner"
    public static let fadeKey = "opacity"
    public static let glideKey = "loom.scroll.glide"
    public static let liftedAncestorLimit = 6

    public static func isRowLifted(_ element: Element, isLifted: (Element) -> Bool) -> Bool {
        sequence(first: element, next: \.parent).prefix(liftedAncestorLimit).contains(where: isLifted)
    }

    public static func verticalDirection(isFlipped: Bool) -> CGFloat {
        isFlipped ? 1 : -1
    }

    public static func shouldCaptureDrawnLayer(isLayerless: Bool, isFirst: Bool) -> Bool {
        isLayerless || !isFirst
    }
}
