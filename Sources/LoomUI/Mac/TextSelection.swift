import Foundation
import LoomBridge
import LoomCore
import LoomCoreAnimationCA

extension TextBox {
    func selectedSpans(_ range: NSRange) -> LoomRichText? {
        hostSpans.map { $0.rich.slice(range) } ?? key.selectedSpans(range, of: string)
    }
    func covers(_ p: CGPoint) -> Bool { p.x >= 0 && p.y >= 0 && p.x <= size.width && p.y <= size.height }
}

extension LoomPlatformView {
    var freezesWindowParticles: Bool {
        guard let window else { return true }
        return !window.isForeground || window.isMiniaturized || !(LoomFrameClock.assumeVisible || window.occlusionState.contains(.visible))
    }
}
