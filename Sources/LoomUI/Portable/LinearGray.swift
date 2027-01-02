import CLoomBridge
import Foundation
import LoomApp; import LoomCore

protocol LoomLinearGraySource {
    func mappingPremultipliedBGRA(_ convert: (inout [UInt8], Int, Int, Int) -> Bool) -> LoomPixelImage
}

enum LoomLinearGray {
    static func image(_ source: some LoomLinearGraySource) -> LoomPixelImage {
        source.mappingPremultipliedBGRA { pixels, width, height, row in
            var pass = LoomPixelBlur()
            pass.grayscale = 1
            return loom_pixels_blur(&pixels, pixels.count, width, height, row, &pass, 1) == LOOM_BRIDGE_DONE
        }
    }
}

#if !canImport(CoreGraphics)
extension LoomPixelImage: LoomLinearGraySource {
    func mappingPremultipliedBGRA(_ convert: (inout [UInt8], Int, Int, Int) -> Bool) -> LoomPixelImage {
        var bytes = pixels
        guard convert(&bytes, width, height, bytesPerRow) else { return self }
        return LoomPixelImage(width: width, height: height, bytesPerRow: bytesPerRow, pixels: bytes) ?? self
    }
}
#endif
