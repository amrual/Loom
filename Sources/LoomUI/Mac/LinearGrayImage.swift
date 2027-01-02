import CLoomBridge
import Foundation
import LoomApp
import LoomCore
import LoomGeometry

enum LoomLinearGray {
    static func image(_ image: LoomPixelImage) -> LoomPixelImage {
        let bounds = CGRect(x: 0, y: 0, width: image.width, height: image.height)
        guard let drawn = LoomBitmap.draw(width: image.width, height: image.height, space: LoomRasterSpace.sRGB, { $0.draw(image, in: bounds) }),
              let source = drawn.dataProvider?.data else { return image }
        var bytes = [UInt8](source as Data), size = LoomPixelSize(width: drawn.width, height: drawn.height)
        var pass = LoomPixelBlur()
        pass.grayscale = 1
        guard loom_pixels_blur(&bytes, bytes.count, &size, drawn.bytesPerRow, &pass, 1) == LOOM_BRIDGE_DONE else { return image }
        return LoomBitmap.image(bytes, width: drawn.width, height: drawn.height, bytesPerRow: drawn.bytesPerRow, space: LoomRasterSpace.sRGB) ?? image
    }
}
