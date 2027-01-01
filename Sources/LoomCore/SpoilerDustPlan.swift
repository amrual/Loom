import Foundation

public enum SpoilerDustPlan {
    public static let wordDensity = 0.35
    public static let fadeDuration = 0.2

    public static func wordUpdate(for rect: CGRect) -> (wordRect: CGRect, birthRate: Float) {
        let w = rect.width - 4, h = rect.height - 4
        if w < 0 || h < 0 { return (.zero, 0) }
        return (CGRect(x: 2, y: 2, width: w, height: h), Float(Double.minimum(100_000, w * h * wordDensity)))
    }
}
