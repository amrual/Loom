import Foundation
import LoomCore
import LoomGeometry

public enum LoomRevealRuntimePlan {
    public static let defaultRasterScale: CGFloat = 2
    public static let fallbackFocusAlpha: CGFloat = 0.4

    static func lightColor(_ theme: LoomTheme) -> LoomColor? {
        theme.colorOrNil(.token("focus")) ?? theme.color(nil, default: "accent").copy(alpha: fallbackFocusAlpha)
    }

    public static func revealContentOffset(rowMinY: CGFloat, scrollMinY: CGFloat, scrollOffsetY: CGFloat) -> CGFloat {
        rowMinY - scrollMinY + scrollOffsetY
    }
}
