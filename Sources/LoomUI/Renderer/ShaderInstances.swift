import CLoomHost
import Foundation
import LoomCore

struct InstanceImage: Hashable {
    let id: UInt32
    let stamp: UInt32

    init(_ id: UInt32) {
        self.id = id
        stamp = loom_image_keep(id, 0)
    }

    var area: Int? {
        let w = Int(loom_image_width(id)), h = Int(loom_image_height(id))
        return InstanceTexture.accepts(width: w, height: h) ? w * h : nil
    }

    func pixels() -> InstancePixels? {
        guard let area else { return nil }
        var pixels = [UInt8](repeating: 0, count: area * 4)
        guard loom_image_copy(id, &pixels, pixels.count) else { return nil }
        return InstancePixels(width: Int(loom_image_width(id)), height: Int(loom_image_height(id)), bgra: pixels)
    }
}

final class ShaderInstances {
    static func asset(_ fields: LoomRecord) -> LoomShaderTextureSpec? {
        guard let spec = LoomShaderTextureSpec(.record(fields)), spec.asset != nil, spec.wrap == .clamp, !spec.mipmapped else { return nil }
        return spec
    }
}
