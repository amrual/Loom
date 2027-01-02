import CLoomBridge
import Foundation
import LoomCore

enum LoomSoftwarePasses {
    static let queue = DispatchQueue(label: "loom.shader.software", qos: .userInitiated)

    static func supports(_ name: String, _ passes: [LoomShaderPass]) -> Bool { name == "identity" && !passes.isEmpty && passes.allSatisfy { $0.name == nil } }

    static func apply(_ passes: [LoomShaderPass], to image: CGImage, size: CGSize, scale: CGFloat) -> CGImage? {
        guard supports("identity", passes), let data = image.dataProvider?.data as Data? else { return nil }
        let looks = passes.map { pass in
            let rect = pass.within ?? .zero
            return LoomPixelBlur(radius: pass.radius, radius_y: pass.radiusY, within: (rect.x, rect.y, rect.z, rect.w),
                                 width: Double(size.width), height: Double(size.height), scale: Double(scale),
                                 has_rect: pass.within == nil ? 0 : 1, extends_edges: pass.extendsEdges ? 1 : 0, linear_light: pass.linearLight ? 1 : 0, grayscale: 0)
        }
        var pixels = [UInt8](data), shown = LoomPixelSize(width: image.width, height: image.height)
        guard loom_pixels_blur(&pixels, pixels.count, &shown, image.bytesPerRow, looks, looks.count) == LOOM_BRIDGE_DONE else { return nil }
        return LoomBitmap.image(Data(pixels.prefix(shown.width * shown.height * 4)), width: shown.width, height: shown.height, bytesPerRow: shown.width * 4, space: LoomRasterSpace.sRGB,
                                bits: 8, format: CGImageAlphaInfo.premultipliedLast.rawValue)
    }
}
