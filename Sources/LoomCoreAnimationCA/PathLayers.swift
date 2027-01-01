import Foundation
import LoomCore
import QuartzCore

public struct LoomCornerRadii: Hashable {
    public var topLeading: CGFloat = 0, topTrailing: CGFloat = 0, bottomLeading: CGFloat = 0, bottomTrailing: CGFloat = 0
    public var continuous = false
    public var drawn = false
    public var masked = false

    public init() {}

    public init?(_ v: Value, fallback: CGFloat) {
        guard case let .record(r) = v, let corners = LoomCornerGeometry(v, fallback: fallback) else { return nil }
        continuous = r["curve"]?.text == "continuous"
        drawn = r["curve"]?.text == "drawn"
        masked = r["curve"]?.text == "path"
        topLeading = corners.topLeading
        topTrailing = corners.topTrailing
        bottomLeading = corners.bottomLeading
        bottomTrailing = corners.bottomTrailing
    }

    private var geometry: LoomCornerGeometry { LoomCornerGeometry(topLeading: topLeading, topTrailing: topTrailing, bottomLeading: bottomLeading, bottomTrailing: bottomTrailing) }
    public var uniform: CGFloat? { geometry.uniform }
    public static let all: CACornerMask = [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMinXMaxYCorner, .layerMaxXMaxYCorner]
    public var maskedCorners: CACornerMask { CACornerMask(rawValue: geometry.mask) }

    public func path(_ rect: CGRect, inset d: CGFloat = 0) -> CGPath {
        let r = rect.insetBy(dx: d, dy: d)
        let corners = geometry.fitted(to: r.size, inset: d, proportional: masked)
        let tl = corners.topLeading, tr = corners.topTrailing
        let bl = corners.bottomLeading, br = corners.bottomTrailing
        let p = CGMutablePath()
        p.move(to: CGPoint(x: r.minX + tl, y: r.minY))
        p.addLine(to: CGPoint(x: r.maxX - tr, y: r.minY))
        if tr > 0 { p.addArc(tangent1End: CGPoint(x: r.maxX, y: r.minY), tangent2End: CGPoint(x: r.maxX, y: r.minY + tr), radius: tr) }
        p.addLine(to: CGPoint(x: r.maxX, y: r.maxY - br))
        if br > 0 { p.addArc(tangent1End: CGPoint(x: r.maxX, y: r.maxY), tangent2End: CGPoint(x: r.maxX - br, y: r.maxY), radius: br) }
        p.addLine(to: CGPoint(x: r.minX + bl, y: r.maxY))
        if bl > 0 { p.addArc(tangent1End: CGPoint(x: r.minX, y: r.maxY), tangent2End: CGPoint(x: r.minX, y: r.maxY - bl), radius: bl) }
        p.addLine(to: CGPoint(x: r.minX, y: r.minY + tl))
        if tl > 0 { p.addArc(tangent1End: CGPoint(x: r.minX, y: r.minY), tangent2End: CGPoint(x: r.minX + tl, y: r.minY), radius: tl) }
        p.closeSubpath()
        return p
    }
}

extension CGMutablePath: LoomPathSink {
    public func pathMove(_ point: CGPoint) { move(to: point) }
    public func pathLine(_ point: CGPoint) { addLine(to: point) }
    public func pathCurve(_ point: CGPoint, control1: CGPoint, control2: CGPoint) { addCurve(to: point, control1: control1, control2: control2) }
    public func pathQuad(_ point: CGPoint, control: CGPoint) { addQuadCurve(to: point, control: control) }
    public func pathClose() { closeSubpath() }
}

public extension LoomPathData {
    static let parsedPathMaxBytes = 4096

    static func path(_ data: String) -> CGPath? {
        guard data.utf8.count <= parsedPathMaxBytes else { return parsePath(data) }
        parsedPathsLock.lock()
        let cached = parsedPaths[data]
        parsedPathsLock.unlock()
        if let cached { return cached }
        guard let parsed = parsePath(data)?.copy() else { return nil }
        parsedPathsLock.lock()
        if parsedPaths.count >= 64 { parsedPaths.removeAll(keepingCapacity: true) }
        parsedPaths[data] = parsed
        parsedPathsLock.unlock()
        return parsed
    }

    static func parsePath(_ data: String) -> CGPath? {
        let path = CGMutablePath()
        return parse(data, into: path) ? path : nil
    }
}

private let parsedPathsLock = NSLock()
private var parsedPaths: [String: CGPath] = [:]

package extension LoomPathOutlineSpec {
    func path(around path: CGPath) -> CGPath {
        let cap: CGLineCap = self.cap == .round ? .round : self.cap == .square ? .square : .butt
        let join: CGLineJoin = self.join == .round ? .round : self.join == .bevel ? .bevel : .miter
        let combined = CGMutablePath()
        for width in widths { combined.addPath(path.copy(strokingWithWidth: width, lineCap: cap, lineJoin: join, miterLimit: 10)) }
        return combined
    }
}

public final class LoomPathMask: LoomActionlessShape {
}
