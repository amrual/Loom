#if LOOM_PORTABLE
import Foundation
import LoomApp; import LoomCore
import LoomGeometry
import LoomNavigation

public final class LoomGradientLayer: SimpleLayer {
    public enum Kind { case axial, radial, conic }

    public var type = Kind.axial { didSet { if type != oldValue { changed(305) } } }
    public var colors: [LoomColor]? { didSet { if colors != oldValue { changed(306) } } }
    public var locations: [NSNumber]? { didSet { if locations != oldValue { changed(307) } } }
    public var startPoint = CGPoint(x: 0.5, y: 0) { didSet { if startPoint != oldValue { changed(308) } } }
    public var endPoint = CGPoint(x: 0.5, y: 1) { didSet { if endPoint != oldValue { changed(309) } } }

    override var drawsItself: Bool { true }

    var shownColors: [LoomColor] { runs?.pose.colors(over: colors) ?? colors ?? [] }
    var shownLocations: [Double]? { runs?.pose.locations(over: locations) ?? locations?.map(\.doubleValue) }
    var shownStartPoint: CGPoint { runs?.pose.point(.startPoint, over: startPoint) ?? startPoint }
    var shownEndPoint: CGPoint { runs?.pose.point(.endPoint, over: endPoint) ?? endPoint }

    override func modelValue(of property: String) -> LoomAnimatedValue? {
        switch property {
        case "colors": return .colors(colors ?? [])
        case "locations": return .numbers(locations?.map(\.doubleValue) ?? [])
        case "startPoint": return .point(startPoint)
        case "endPoint": return .point(endPoint)
        default: return super.modelValue(of: property)
        }
    }
}

public final class LoomShapeLayer: SimpleLayer {
    public var path: LoomShapePath? { didSet { if path != oldValue { changed(310) } } }
    public var fillColor: LoomColor? = .black { didSet { if fillColor != oldValue { changed(311) } } }
    public var strokeColor: LoomColor? { didSet { if strokeColor != oldValue { changed(312) } } }
    public var lineWidth: CGFloat = 1 { didSet { if lineWidth != oldValue { changed(313) } } }
    public var lineCap = LoomStrokeCap.butt { didSet { if lineCap != oldValue { changed(314) } } }
    public var lineJoin = LoomStrokeJoin.miter { didSet { if lineJoin != oldValue { changed(315) } } }
    public var miterLimit: CGFloat = 10 { didSet { if miterLimit != oldValue { changed(316) } } }
    public var fillRule = LoomPathFillRule.winding { didSet { if fillRule != oldValue { changed(317) } } }
    public var strokeStart: CGFloat = 0 { didSet { if strokeStart != oldValue { changed(318) } } }
    public var strokeEnd: CGFloat = 1 { didSet { if strokeEnd != oldValue { changed(319) } } }

    override var drawsItself: Bool { true }

    var shownPath: LoomShapePath? { runs?.pose.path ?? path }
    var shownFill: LoomColor? { runs?.pose.color(.fillColor, over: fillColor) ?? fillColor }
    var shownStroke: LoomColor? { runs?.pose.color(.strokeColor, over: strokeColor) ?? strokeColor }
    var shownLineWidth: CGFloat { runs?.pose.number(.lineWidth, over: lineWidth) ?? lineWidth }
    var shownMiterLimit: CGFloat { runs?.pose.number(.miterLimit, over: miterLimit) ?? miterLimit }
    var shownStrokeStart: CGFloat { runs?.pose.number(.strokeStart, over: strokeStart, in: 0 ... 1) ?? strokeStart }
    var shownStrokeEnd: CGFloat { runs?.pose.number(.strokeEnd, over: strokeEnd, in: 0 ... 1) ?? strokeEnd }

    var roundedCut: LoomShapePath.Rounded? {
        guard strokeColor == nil, sublayers?.isEmpty != false, mask == nil, shownOpacity == 1, placedTransform.isIdentity, let rounded = shownPath?.rounded, shownFill?.alpha == 1 else { return nil }
        let scrolled = playedScroll ?? .zero
        return LoomShapePath.Rounded(rect: rounded.rect.offsetBy(dx: runFrame.minX + scrolled.x, dy: runFrame.minY + scrolled.y), corners: rounded.corners)
    }

    override func modelValue(of property: String) -> LoomAnimatedValue? {
        switch property {
        case "fillColor": return .color(fillColor ?? .clear)
        case "strokeColor": return .color(strokeColor ?? .clear)
        case "lineWidth": return .number(lineWidth)
        case "miterLimit": return .number(miterLimit)
        case "strokeStart": return .number(strokeStart)
        case "strokeEnd": return .number(strokeEnd)
        default: return super.modelValue(of: property)
        }
    }
}

extension LoomShapePath {
    static let circle: CGFloat = 0.5522847498307936

    init(rounded rect: CGRect, corners: LoomCornerGeometry) {
        self.init(roundedRect: rect, topLeading: (corners.topLeading, corners.topLeading), topTrailing: (corners.topTrailing, corners.topTrailing),
                  bottomTrailing: (corners.bottomTrailing, corners.bottomTrailing), bottomLeading: (corners.bottomLeading, corners.bottomLeading))
        rounded = Rounded(rect: rect, corners: corners)
    }

    init(roundedRect rect: CGRect, topLeading tl: (CGFloat, CGFloat), topTrailing tr: (CGFloat, CGFloat), bottomTrailing br: (CGFloat, CGFloat), bottomLeading bl: (CGFloat, CGFloat)) {
        self.init()
        let k = 1 - Self.circle
        let (l, t, r, b) = (rect.minX, rect.minY, rect.maxX, rect.maxY)
        elements = [.move(CGPoint(x: l + tl.0, y: t)), .line(CGPoint(x: r - tr.0, y: t)),
                    .curve(CGPoint(x: r - tr.0 * k, y: t), CGPoint(x: r, y: t + tr.1 * k), CGPoint(x: r, y: t + tr.1)),
                    .line(CGPoint(x: r, y: b - br.1)),
                    .curve(CGPoint(x: r, y: b - br.1 * k), CGPoint(x: r - br.0 * k, y: b), CGPoint(x: r - br.0, y: b)),
                    .line(CGPoint(x: l + bl.0, y: b)),
                    .curve(CGPoint(x: l + bl.0 * k, y: b), CGPoint(x: l, y: b - bl.1 * k), CGPoint(x: l, y: b - bl.1)),
                    .line(CGPoint(x: l, y: t + tl.1)),
                    .curve(CGPoint(x: l, y: t + tl.1 * k), CGPoint(x: l + tl.0 * k, y: t), CGPoint(x: l + tl.0, y: t)),
                    .close]
    }

    init?(data: String) {
        guard let steps = LoomPathData.steps(data) else { return nil }
        self.init(elements: steps)
    }

    package func mapped(_ transform: (CGPoint) -> CGPoint) -> LoomShapePath {
        var next = LoomShapePath()
        next.elements = elements.map { element in
            switch element {
            case let .move(point): return .move(transform(point))
            case let .line(point): return .line(transform(point))
            case let .curve(first, second, end): return .curve(transform(first), transform(second), transform(end))
            case .close: return .close
            }
        }
        return next
    }

    package var data: String {
        elements.map {
            switch $0 {
            case let .move(point): "M\(point.x) \(point.y)"
            case let .line(point): "L\(point.x) \(point.y)"
            case let .curve(first, second, end): "C\(first.x) \(first.y) \(second.x) \(second.y) \(end.x) \(end.y)"
            case .close: "Z"
            }
        }.joined()
    }

    func moved(to other: LoomShapePath, by part: CGFloat) -> LoomShapePath? {
        guard elements.count == other.elements.count else { return nil }
        func mix(_ a: CGPoint, _ b: CGPoint) -> CGPoint { CGPoint(x: a.x + (b.x - a.x) * part, y: a.y + (b.y - a.y) * part) }
        var next = LoomShapePath()
        for (from, to) in zip(elements, other.elements) {
            switch (from, to) {
            case let (.move(a), .move(b)): next.elements.append(.move(mix(a, b)))
            case let (.line(a), .line(b)): next.elements.append(.line(mix(a, b)))
            case let (.curve(a, b, c), .curve(d, e, f)): next.elements.append(.curve(mix(a, d), mix(b, e), mix(c, f)))
            case (.close, .close): next.elements.append(.close)
            default: return nil
            }
        }
        return next
    }
}

public extension LoomImageOptions {
    func cornerPath(in rect: CGRect) -> LoomShapePath {
        LoomShapePath(rounded: rect, corners: LoomCornerGeometry(topLeading: topLeft, topTrailing: topRight, bottomLeading: bottomLeft, bottomTrailing: bottomRight).fitted(to: rect.size))
    }
}

public extension SimpleLayer {
    var maskCorners: LoomCornerGeometry? {
        guard let cut = (mask as? LoomShapeLayer)?.roundedCut, cut.rect == CGRect(origin: .zero, size: runFrame.size) else { return nil }
        return cut.corners
    }

    internal var maskClip: LoomRoundedClip? {
        guard let mask, slotFade == nil, mask.name != LoomKeyframeMirrorSampling.maskName, mask.paintedFill?.alpha == 1,
              mask.picture == nil, mask.sublayers?.isEmpty != false else { return nil }
        if let shape = mask as? LoomShapeLayer, shape.shownPath?.isEmpty == false { return nil }
        if let gradient = mask as? LoomGradientLayer, !gradient.runFrame.isEmpty, !gradient.shownColors.isEmpty { return nil }
        return LoomRoundedClip(mask.runFrame, corners: mask.cutCorners ?? LoomCornerGeometry(topLeading: 0, topTrailing: 0, bottomLeading: 0, bottomTrailing: 0))
    }

    var cutCorners: LoomCornerGeometry? {
        if let maskCorners { return maskCorners }
        guard shownCornerRadius > 0 else { return nil }
        let radii = maskedCorners.radii(shownCornerRadius)
        return LoomCornerGeometry(topLeading: radii.topLeft, topTrailing: radii.topRight, bottomLeading: radii.bottomLeft, bottomTrailing: radii.bottomRight)
    }
}

public extension LoomEffects {
    static func shapeLayer(scale: CGFloat) -> LoomShapeLayer {
        let layer = LoomShapeLayer()
        layer.contentsScale = scale
        return layer
    }
}
#endif
