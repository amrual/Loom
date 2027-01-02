import Foundation
import LoomCore

@_spi(LoomDesktop) public enum LoomElementTexture {
    public static func pixels(_ size: CGSize, scale: CGFloat) -> (width: Int, height: Int)? {
        guard let width = Int(exactly: ceil(size.width * scale)), let height = Int(exactly: ceil(size.height * scale)),
              LoomShaderTextureSpec.valid(width, height) else { return nil }
        return (width, height)
    }
}
