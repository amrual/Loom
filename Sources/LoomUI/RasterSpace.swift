import Foundation

extension LoomRasterSpace {
    public static let sRGB = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
    public static var device: CGColorSpace { CGColorSpaceCreateDeviceRGB() }
    private static let lock = NSLock()
    private static var known = [sRGB]

    static func canonical(_ space: CGColorSpace?) -> CGColorSpace {
        guard let space, space.model == .rgb else { return sRGB }
        lock.lock()
        defer { lock.unlock() }
        if let hit = known.first(where: { $0 === space }) ?? known.first(where: { $0 == space }) { return hit }
        if known.count >= 16 { known.removeLast() }
        known.append(space)
        return space
    }

    public static func context(width: Int, height: Int, space: CGColorSpace = sRGB) -> CGContext? {
        guard space.model == .rgb else { return nil }
        return CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: LoomBitmap.rowBytes(width), space: space, bitmapInfo: LoomBitmap.bgra)
    }

    static func isChromatic(_ color: CGColor) -> Bool {
        guard let c = color.converted(to: sRGB, intent: .defaultIntent, options: nil)?.components, c.count >= 3 else { return false }
        return isChromatic(red: Double(c[0]), green: Double(c[1]), blue: Double(c[2]))
    }

    static func isChromatic(_ image: CGImage) -> Bool {
        let w = image.width, h = image.height
        guard w <= (1 << 20) / h,
              let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        guard let pixels = ctx.makeImage()?.dataProvider?.data else { return false }
        return isChromaticRGBA(Array(pixels as Data))
    }

    static func drawn(_ image: CGImage, space: CGColorSpace) -> CGImage {
        guard isChromatic(image), let bitmap = LoomBitmap(width: image.width, height: image.height, space: space, bitsPerComponent: 16, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder16Little.rawValue) else { return image }
        bitmap.context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        return bitmap.makeImage() ?? image
    }
}
