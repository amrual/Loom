import CLoomBridge
import CLoomHost
import Foundation
import LoomCore

extension Screen {
    public func cancelScroll() {
        cancelRustScroll()
        painter.swipes.lift()
        for child in nested.values { child.cancelScroll() }
    }

    #if os(Linux)
    static var endsScrollAtRest = false
    #else
    static var endsScrollAtRest = true
    #endif

    static let gestureTimeout = 0.25
    static let wheelLineHeight = 40.0
    static let wheelNotchLines = 3.0
}
