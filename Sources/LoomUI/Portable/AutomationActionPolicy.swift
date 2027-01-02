import Foundation
import LoomCore

enum AutomationActionPolicy {
    static func canSelect(isSegments: Bool, disabled: Bool, busy: Bool) -> Bool {
        isSegments && !disabled && !busy
    }

    static func canType(visible: Bool, disabled: Bool, isTextField: Bool, hasBindingOrChange: Bool) -> Bool {
        visible && !disabled && isTextField && hasBindingOrChange
    }
}

extension LoomElementReach.Advice {
    package static let automation = Self(outside: "scroll to it with scroll(…) or set width and height in the mock file", clipped: "scroll to it with scroll(…, id:)")
}
