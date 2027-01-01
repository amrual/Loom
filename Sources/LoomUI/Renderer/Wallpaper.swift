import Foundation
import LoomApp; import LoomCore

extension Painter {
    private func picture(of image: LoomPixelImage) -> (id: UInt32?, size: CGSize)? {
        if themePattern?.image !== image || themePattern?.picture.exists == false { themePattern = OwnedDerivedImage(image.packedPixels, width: UInt32(image.width)).map { (image, $0) } }
        return themePattern.map { ($0.picture.id, image.pixelSize) }
    }

    func releaseOldPattern() {
        guard let cached = themePattern, let needs = type.patternOwner?.runtime.handle?.observe([.string("needsWallpaper")]) else { return }
        if needs.firstFlag, case let .pattern(image, _, _, _, _)? = palette.wallpaper().mode, image === cached.image { return }
        themePattern = nil
    }

    func themeWallpaperPicture() -> UInt32? {
        guard case let .pattern(image, _, _, _, _)? = palette.wallpaper().mode else { return nil }
        if let screen = Screen.rustResourceOwner, screen.painter === self { type.patternOwner = screen }
        return picture(of: image)?.id
    }
}
