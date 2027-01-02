import CLoomBridge
import LoomCore

private struct IconPaintContext: LoomIconPaintTarget {
    let context: CGContext

    func save() { context.saveGState() }
    func restore() { context.restoreGState() }
    func draw(_ image: CGImage, in rect: CGRect) { context.draw(image, in: rect) }
    func clip(_ rect: CGRect, mask: CGImage) { context.clip(to: rect, mask: mask) }
    func beginLayer() { context.beginTransparencyLayer(auxiliaryInfo: nil) }
    func sourceIn() { context.setBlendMode(.sourceIn) }
    func fill(_ rect: CGRect, color: CGColor) {
        context.setFillColor(color)
        context.fill(rect)
    }
    func endLayer() { context.endTransparencyLayer() }
}

extension LoomIconBitmap {
    public func colored(tint: CGColor? = nil) -> CGImage? {
        guard tint != nil || color != nil else { return image }
        let rect = CGRect(x: 0, y: 0, width: image.width, height: image.height)
        return LoomBitmap.draw(width: image.width, height: image.height, space: LoomRasterSpace.sRGB) { ctx in
            paint(on: IconPaintContext(context: ctx), rect: rect, tint: tint)
        }
    }

    public func draw(in ctx: CGContext, rect: CGRect, tint: CGColor? = nil) {
        paint(on: IconPaintContext(context: ctx), rect: rect, tint: tint)
    }
}

public final class LoomIconRaster {
    public typealias Statistics = LoomIconRasterStatistics

    public static let shared = LoomIconRaster(byteLimit: 16 << 20, countLimit: 4096)

    fileprivate static let black = LoomVectorRender.color(0x000000ff)
    private let cache: LoomIconRasterCache

    public init(byteLimit: Int, countLimit: Int) {
        self.cache = LoomIconRasterCache(byteLimit: byteLimit, countLimit: countLimit)
    }

    public func bitmap(_ vector: LoomVector, size: CGSize? = nil, scale: CGFloat) -> LoomIconBitmap? {
        let size = size ?? vector.size
        var icon = LoomIconRequest()
        icon.size = (Double(size.width), Double(size.height))
        icon.scale = scale
        _ = loom_picture_layer_open(.init(), 1, false, nil, &icon)
        let (pw, ph) = icon.pixels
        guard pw > 0 else { return nil }
        let color = vector.solidColor.map { LoomVectorRender.color($0) }
        let image = cache.image(vector, width: pw, height: ph, mask: color != nil) {
            color == nil
                ? LoomVectorRender.render(vector, width: pw, height: ph, current: LoomIconRaster.black, tint: nil)
                : LoomIconRaster.mask(vector, width: pw, height: ph, size: size)
        }
        return image.map { LoomIconBitmap(image: $0, color: color) }
    }

    public func image(_ vector: LoomVector, size: CGSize? = nil, scale: CGFloat, tint: CGColor? = nil) -> CGImage? {
        bitmap(vector, size: size, scale: scale)?.colored(tint: tint)
    }

    static func mask(_ vector: LoomVector, width pw: Int, height ph: Int, size: CGSize) -> CGImage? {
        guard let ctx = CGContext(data: nil, width: pw, height: ph, bitsPerComponent: 8, bytesPerRow: pw, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue) else { return nil }
        ctx.scaleBy(x: CGFloat(pw) / size.width, y: CGFloat(ph) / size.height)
        ctx.translateBy(x: 0, y: size.height)
        ctx.scaleBy(x: 1, y: -1)
        LoomVectorRender.draw(vector, in: ctx, rect: CGRect(origin: .zero, size: size), current: LoomIconRaster.black, tint: nil)
        return ctx.makeImage()
    }

    public var statistics: Statistics { cache.statistics }

    public func removeAll() { cache.removeAll() }
}

public final class LoomIconDrawing {
    public let vector: LoomVector

    public init(_ vector: LoomVector) { self.vector = vector }

    public func draw(in ctx: CGContext, rect: CGRect, flipped: Bool) {
        guard rect.width > 0, rect.height > 0 else { return }
        ctx.saveGState()
        if !flipped {
            ctx.translateBy(x: 0, y: rect.minY + rect.maxY)
            ctx.scaleBy(x: 1, y: -1)
        }
        LoomVectorRender.draw(vector, in: ctx, rect: rect, current: LoomIconRaster.black, tint: nil)
        ctx.restoreGState()
    }
}
