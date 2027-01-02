import CLoomBridge
import Foundation
import LoomCore

extension LoomMenuNavigation {
    public static func returnKeyEquivalent(key: String, modifiers: LoomModifierFlags) -> String? {
        ReturnKey(modifiers).label(for: key)
    }

    public static func keyEquivalent(for event: LoomInputEvent) -> String? {
        let command = event.eventModifiers.intersection([.command, .shift, .option, .control]) == .command
        return shortcut((event.characters ?? "").lowercased(), code: event.keyCode, command: command)
    }
}

extension LoomMenuStroke {
    init(_ event: LoomInputEvent, shortcut: Bool = false) {
        self.init(time: ProcessInfo.processInfo.systemUptime, modifiers: UInt32(truncatingIfNeeded: event.eventModifiers.rawValue),
                  code: event.keyCode, rtl: LoomPlatformView.interfaceRightToLeft, repeated: event.isARepeat,
                  shortcut: shortcut, down: event.eventKind == .keyDown)
    }
}

extension LoomMenuEventPolicy.EventKind {
    private static let kinds: [LoomEventKind] = [.primaryDown, .secondaryDown, .otherDown, .primaryUp, .secondaryUp, .moved, .entered, .exited, .scroll]
    init(_ event: LoomInputEvent) { self = event.eventKind == .keyDown ? .keyDown(event.keyCode) : Self.kinds.firstIndex(of: event.eventKind).map { Self(code: UInt32($0)) } ?? .other }
}
