import CLoomBridge
import Foundation
import LoomNavigation

public enum ViewControllerStyle: UInt8 {
    case push, pop, none

    init(_ code: UInt8) { self = Self(rawValue: code) ?? .none }
}

typealias NavigationTransition = LoomStackLock

extension LoomStackLock {
    var style: ViewControllerStyle { ViewControllerStyle(motion) }

    init(_ requested: ViewControllerStyle, attached: Bool, swiping: Bool, leavesStack: Bool, keepLeft: CGFloat, navigation: LoomNavigationController<LoomScreenHost>? = nil) {
        let request = LoomStackRequest(keep: keepLeft, style: requested.rawValue, attached: attached, swiping: swiping, leaves: leavesStack)
        self = navigation?.lock(true, request) ?? loom_stack_lock(0, true, request)
    }
}
