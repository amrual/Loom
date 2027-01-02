import CLoomBridge
import Foundation
import LoomCore

extension LoomMenuNavigation {
    public static func returnKeyEquivalent(key: String, modifiers: LoomModifierFlags) -> String? {
        ReturnKey(modifiers).label(for: key)
    }
}

extension LoomMenuStroke {
    init(_ event: LoomInputEvent, priority: Bool = false) {
        self.init(time: ProcessInfo.processInfo.systemUptime, modifiers: UInt32(truncatingIfNeeded: event.eventModifiers.rawValue),
                  code: event.keyCode, rtl: LoomPlatformView.interfaceRightToLeft, repeated: event.isARepeat,
                  priority: priority, down: event.eventKind == .keyDown)
    }
}

extension LoomMenuEventPolicy.EventKind {
    private static let kinds: [LoomEventKind] = [.primaryDown, .secondaryDown, .otherDown, .primaryUp, .secondaryUp, .moved, .entered, .exited, .scroll]
    init(_ event: LoomInputEvent) { self = event.eventKind == .keyDown ? .keyDown(event.keyCode) : Self.kinds.firstIndex(of: event.eventKind).map { Self(code: UInt32($0)) } ?? .other }
}
