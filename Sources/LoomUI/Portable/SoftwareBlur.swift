import CLoomBridge
import Foundation
import LoomCore

enum LoomSoftwarePasses {
    static let maxPixels = 4096 * 4096
    static let maxSigma: Float = 16

    static func blurred(_ data: Data, width: Int, height: Int, stride: Int, passes: [LoomShaderPass], size: CGSize, scale: CGFloat) -> Data? {
        guard LoomSoftwarePassPolicy.acceptsPixels(width: width, height: height, maxPixels: maxPixels),
              passes.allSatisfy({ $0.name == nil }) else { return nil }
        let looks = passes.map { pass in
            let rect = pass.within ?? .zero
            return LoomPixelBlur(radius: pass.radius, radius_y: pass.radiusY, within: (rect.x, rect.y, rect.z, rect.w),
                                 width: Double(size.width), height: Double(size.height), scale: Double(scale),
                                 has_rect: pass.within == nil ? 0 : 1, extends_edges: pass.extendsEdges ? 1 : 0, linear_light: pass.linearLight ? 1 : 0, grayscale: 0)
        }
        var pixels = [UInt8](data)
        guard loom_pixels_blur(&pixels, pixels.count, width, height, stride, looks, looks.count) == LOOM_BRIDGE_DONE else { return nil }
        return Data(pixels.prefix(width * height * 4))
    }

    static func downscaleFactor(largestRadius: Float, width: Int, height: Int, scale: CGFloat) -> Int {
        var factor = 1
        while largestRadius * Float(scale) / Float(factor) > maxSigma, width / (factor * 2) >= 2, height / (factor * 2) >= 2 { factor *= 2 }
        return factor
    }

    static func report(_ state: UInt32) {
        #if DEBUG
        if state != LOOM_BRIDGE_DONE { failure }
        #endif
    }

    #if DEBUG
    private static let failure: Void = NSLog("Loom: rust/pixels refused a blur, the picture stays as it was")
    #endif
}
