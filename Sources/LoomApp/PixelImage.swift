import Foundation
import LoomCore
import LoomGeometry

#if canImport(CoreGraphics)
public typealias LoomPixelImage = CGImage
package extension LoomPixelImage {
    static let packsBGRARows = true
}
#else
public final class LoomPixelImage: Equatable {
    public static func == (a: LoomPixelImage, b: LoomPixelImage) -> Bool { a === b }

    public let width, height, bytesPerRow: Int
    public let pixels: [UInt8]

    public init?(width: Int, height: Int, bytesPerRow: Int, pixels: [UInt8]) {
        guard width > 0, height > 0, bytesPerRow / 4 >= width, pixels.count / bytesPerRow >= height else { return nil }
        (self.width, self.height, self.bytesPerRow, self.pixels) = (width, height, bytesPerRow, pixels)
    }

    package static let packsBGRARows = false

    package static func bgra(width: Int, height: Int, bytesPerRow: Int, pixels: [UInt8], space: LoomColorSpace) -> LoomPixelImage? {
        LoomPixelImage(width: width, height: height, bytesPerRow: bytesPerRow, pixels: pixels)
    }

    package func bgraPixels(space: LoomColorSpace) -> (bytesPerRow: Int, pixels: [UInt8])? {
        (bytesPerRow, pixels)
    }

    public func cropping(to rect: CGRect) -> LoomPixelImage? {
        guard !rect.isNull, rect.minX.isFinite, rect.minY.isFinite, rect.maxX.isFinite, rect.maxY.isFinite else { return nil }
        let left = Int(max(0, min(CGFloat(width), rect.minX.rounded(.down)))), right = Int(max(0, min(CGFloat(width), rect.maxX.rounded(.up))))
        let top = Int(max(0, min(CGFloat(height), rect.minY.rounded(.down)))), bottom = Int(max(0, min(CGFloat(height), rect.maxY.rounded(.up))))
        guard right > left, bottom > top else { return nil }
        var cropped: [UInt8] = []
        cropped.reserveCapacity((right - left) * (bottom - top) * 4)
        for row in top ..< bottom { cropped.append(contentsOf: pixels[row * bytesPerRow + left * 4 ..< row * bytesPerRow + right * 4]) }
        return LoomPixelImage(width: right - left, height: bottom - top, bytesPerRow: (right - left) * 4, pixels: cropped)
    }
}
#endif

public extension LoomPixelImage {
    var pixelSize: CGSize { CGSize(width: CGFloat(width), height: CGFloat(height)) }
    func pointSize(scale: CGFloat) -> CGSize {
        let divisor = scale > 0 ? scale : 1
        return CGSize(width: CGFloat(width) / divisor, height: CGFloat(height) / divisor)
    }
}

package extension LoomPixelImage {
    var rasterByteCount: Int { bytesPerRow * height }
}

public final class ImageRenderData {
    public let thumbnailData, fullSizeData: Data?
    public let fullSizeComplete: Bool
    public let thumbnailIdentity, fullSizeIdentity: String?

    public init(_ thumbnailData: Data?, _ fullSizeData: Data?, _ fullSizeComplete: Bool, thumbnailIdentity: String? = nil, fullSizeIdentity: String? = nil) {
        (self.thumbnailData, self.fullSizeData, self.fullSizeComplete) = (thumbnailData, fullSizeData, fullSizeComplete)
        self.thumbnailIdentity = thumbnailData == nil ? nil : thumbnailIdentity
        self.fullSizeIdentity = fullSizeData == nil || !fullSizeComplete ? nil : fullSizeIdentity
    }
}

public final class LoomImageRequest {
    private var onCancel: (() -> Void)?

    public init(cancel: @escaping () -> Void) { onCancel = cancel }

    public func cancel() {
        let f = onCancel
        onCancel = nil
        f?()
    }

    deinit { onCancel?() }
}

public struct LoomImageOptions: Hashable, Sendable {
    public var contentMode: String
    public var topLeft, topRight, bottomLeft, bottomRight, blur: CGFloat

    public init(contentMode: String = "fill", topLeft: CGFloat = 0, topRight: CGFloat = 0, bottomLeft: CGFloat = 0, bottomRight: CGFloat = 0, blur: CGFloat = 0) {
        self.contentMode = contentMode
        (self.topLeft, self.topRight, self.bottomLeft, self.bottomRight, self.blur) = (topLeft, topRight, bottomLeft, bottomRight, blur)
    }

    public init(radius: CGFloat, contentMode: String = "fill", blur: CGFloat = 0) {
        self.init(contentMode: contentMode, topLeft: radius, topRight: radius, bottomLeft: radius, bottomRight: radius, blur: blur)
    }

    public var hasCorners: Bool { topLeft > 0 || topRight > 0 || bottomLeft > 0 || bottomRight > 0 }
}
