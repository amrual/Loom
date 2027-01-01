import CLoomHost
import Foundation
import LoomCore

extension Screen {
    var holdsSwitch: Bool {
        guard let pressed = painter.pressed else { return false }
        let found = pressed.kind == .toggle ? pressed : pointerPress.flatMap { hit($0.start, { $0.kind == .toggle && !$0.style.disabled })?.element }
        return found.map { !$0.style.disabled && painter.below(pressed, $0) } == true
    }

    func cancelToggle() -> Bool {
        var cancelled = false
        for child in nested.values where child.cancelToggle() { cancelled = true }
        guard holdsSwitch else { return cancelled }
        if drawsRustPage { hostedPointer([[.int(7)]], at: .zero, modifiers: 0) }
        painter.pressed = nil
        endPress()
        requestHostFrame(271)
        return true
    }
}
