import Foundation
import LoomGeometry

public enum LoomPresentationHostPlan {
    public static let dropKey = "loom.flight.drop"
    public static let standInFadeKey = "loom.flight.standIn"
    public static let standInPollInterval = 0.05
    public static let standInFadeDuration = 0.1

    public static func parkedFrame(snapshotFrame: CGRect?, launchFrame: CGRect) -> CGRect { snapshotFrame ?? launchFrame }

    public static func shouldMaskParked(cornerRadius: CGFloat) -> Bool {
        cornerRadius > 0
    }

    public static func shouldReleaseOverlay(usesOverlay: Bool, hasDropAnimation: @autoclosure () -> Bool) -> Bool {
        !usesOverlay && !hasDropAnimation()
    }

    public static func shouldFadeStandIn(now: Double, until: Double, hasVisiblePixels: @autoclosure () -> Bool) -> Bool {
        now >= until || hasVisiblePixels()
    }
}
