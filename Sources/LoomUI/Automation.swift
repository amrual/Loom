import Foundation
import LoomCore

extension CALayer: InspectionOutlineLayer {}

extension LoomPlatformView {
    @_spi(LoomTools) public static func withSoftwareSnapshot<T>(_ body: () throws -> T) rethrows -> T {
        let glass = (LoomGlassTemplates.available, LoomGlassTemplates.cache)
        (LoomGlassTemplates.available, LoomGlassTemplates.cache) = (false, [:])
        defer {
            (LoomGlassTemplates.available, LoomGlassTemplates.cache) = glass
        }
        return try body()
    }
}
