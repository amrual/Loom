import CLoomBridge
import CLoomHost
import Foundation
import LoomCore

struct HostWheel {
    var dx = 0.0
    var dy = 0.0
    var precise = true
    var momentum: LoomEventPhase = []
}

extension Screen {
    var holdsPagingAxis: Bool {
        let now = clock.now
        return scrollRouter.isLocked(at: max(now, scrollRouter.lastEventTime ?? now))
    }

    public func cancelScroll() {
        Self.touchedScroll = nil
        scrollRouter.reset()
        cancelRustScroll()
        endLiveScroll()
        painter.swipes.lift()
        for child in nested.values { child.cancelScroll() }
    }

    #if os(Linux)
    static var endsScrollAtRest = false
    #else
    static var endsScrollAtRest = true
    #endif

    static let wheelLineHeight = 40.0
    static let wheelNotchLines = 3.0
}

extension Screen {
    public static var rollsWheel = false
}
