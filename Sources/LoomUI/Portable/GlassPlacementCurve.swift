import Foundation

public enum LoomGlassPlacementCurve {
    public static func isGeometryPath(_ path: String) -> Bool {
        path == "position" || path.hasPrefix("position.") || path == "bounds" || path.hasPrefix("bounds.")
    }
}
