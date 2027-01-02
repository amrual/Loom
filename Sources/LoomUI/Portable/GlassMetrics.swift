import Foundation
import LoomCore

struct LoomGlassKey: Hashable {
    let dark: Bool
    let tint: [CGFloat]
    var shaped = false
}
