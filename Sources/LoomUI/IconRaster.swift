import CLoomBridge
import Foundation
import LoomCore

public struct LoomIconBitmap {
    public let image: CGImage
    public let color: CGColor?

    public var isMask: Bool { color != nil }

    public func colored(tint: CGColor? = nil) -> CGImage? {
        guard tint != nil || color != nil else { return image }
        return LoomBitmap.draw(width: image.width, height: image.height, space: LoomRasterSpace.sRGB) { ctx in
            draw(in: ctx, rect: CGRect(x: 0, y: 0, width: image.width, height: image.height), tint: tint)
        }
    }

    public func draw(in ctx: CGContext, rect: CGRect, tint: CGColor? = nil) {
        guard rect.width > 0, rect.height > 0 else { return }
        guard let fill = tint ?? color else { return ctx.draw(image, in: rect) }
        ctx.saveGState()
        defer { ctx.restoreGState() }
        if isMask {
            ctx.clip(to: rect, mask: image)
        } else {
            ctx.beginTransparencyLayer(auxiliaryInfo: nil)
            ctx.draw(image, in: rect)
            ctx.setBlendMode(.sourceIn)
        }
        ctx.setFillColor(fill)
        ctx.fill(rect)
        if !isMask { ctx.endTransparencyLayer() }
    }
}

public final class LoomIconRaster {
    public struct Statistics: Equatable {
        public var hits = 0
        public var misses = 0
        public var bytes = 0
        public var count = 0
    }

    private struct Key: Hashable {
        let digest: UInt64
        let width: Int
        let height: Int
        let mask: Bool
    }

    public static let shared = LoomIconRaster(byteLimit: 16 << 20, countLimit: 4096)

    fileprivate static let black = LoomVectorRender.color(0x000000ff)
    private let lock = NSLock()
    private let images: LoomImageCache<Key>
    private var counts = Statistics()

    public init(byteLimit: Int, countLimit: Int) {
        images = LoomImageCache(byteLimit: byteLimit, countLimit: countLimit)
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
        let image = lock.withLock { () -> CGImage? in
            let key = Key(digest: vector.digest, width: pw, height: ph, mask: color != nil)
            if let known = images.get(key) {
                counts.hits += 1
                return known
            }
            counts.misses += 1
            let made = color == nil
                ? LoomVectorRender.render(vector, width: pw, height: ph, current: LoomIconRaster.black, tint: nil)
                : LoomIconRaster.mask(vector, width: pw, height: ph, size: size)
            images.set(key, made)
            return made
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

    public var statistics: Statistics { lock.withLock { Statistics(hits: counts.hits, misses: counts.misses, bytes: images.bytes, count: images.count) } }

    public func removeAll() { lock.withLock { images.removeAll() } }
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
