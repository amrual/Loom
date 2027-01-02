import Foundation
import LoomCore

struct LoomSourceImageKey: Hashable {
    let name: String
    let width: CGFloat
    let height: CGFloat
    let scale: CGFloat
    let options: LoomImageOptions?
    var tint: UInt64? = nil
    var gray = false
    var greyTint = false
}
