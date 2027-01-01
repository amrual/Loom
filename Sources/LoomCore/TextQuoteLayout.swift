import Foundation

public enum TextQuoteMetrics {
    public static let gap: CGFloat = 20
    public static let headerSpace: CGFloat = 20
    public static let headerBar: CGFloat = 22
    public static let headerInset: CGFloat = 8
    public static let bar: CGFloat = 3
    public static let radius: CGFloat = 3
    public static let fillAlpha: CGFloat = 0.1
    public static let codeFillAlpha: CGFloat = 0.25
    public static let headerFillAlpha: CGFloat = 0.2
    @inlinable public static func backgroundAlpha(code: Bool) -> CGFloat { code ? codeFillAlpha : fillAlpha }
    @inlinable public static func headerFrame(in frame: CGRect, hasHeader: Bool) -> CGRect? { hasHeader ? CGRect(x: frame.minX, y: frame.minY, width: frame.width, height: headerBar) : nil }
    @inlinable public static func headerOrigin(in frame: CGRect, ascent: CGFloat, height: CGFloat) -> CGPoint { CGPoint(x: frame.minX + headerInset, y: frame.minY + headerBaseline(ascent: ascent, height: height)) }
    @inlinable public static func barFrame(in frame: CGRect, width: CGFloat = bar) -> CGRect { CGRect(x: frame.minX, y: frame.minY, width: width, height: frame.height) }
    public static func headerBaseline(ascent: CGFloat, height: CGFloat) -> CGFloat { floor((headerBar - height) / 2) - 1 + ceil(ascent) }

    public static func icon(_ size: CGSize, in box: CGRect, hasHeader: Bool) -> CGRect {
        let inset: CGFloat = hasHeader ? 3 : 4
        return CGRect(x: box.maxX - inset - size.width, y: box.minY + (hasHeader ? (headerBar - size.height) / 2 : inset), width: size.width, height: size.height)
    }
}
