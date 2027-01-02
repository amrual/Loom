#if os(Linux) || os(Windows)
import CLoomHost
import PlatformServices

package final class HostShortcuts: DesktopShortcutMonitor {
    private static let receivers = HostReplies<PlatformShortcutEvent>()

    package init() {}

    package func monitorShortcuts(_ handler: @escaping (PlatformShortcutEvent) -> Void) -> PlatformObservation? {
        let id = Self.receivers.add(handler)
        let observation = PlatformBlockObservation {
            Self.receivers.remove(id)
            loom_shortcuts_stop(id)
        }
        return loom_shortcuts_observe(id) { id, kind, code, flags in
            HostMainQueue.async { HostShortcuts.receivers.send(id, HostShortcuts.event(kind, code, flags)) }
        } ? observation : nil
    }

    private static func event(_ kind: UInt32, _ code: UInt32, _ flags: UInt32) -> PlatformShortcutEvent {
        switch kind {
        case 1, 2: return .keyDown(UInt16(code), isRepeat: kind == 2)
        case 3: return .keyUp(UInt16(code))
        case 4: return .mouseDown(Int(code))
        case 5: return .mouseUp(Int(code))
        case 6, 7: return .modifierChanged(keyCode: UInt16(code), flags: UInt(flags), isPressed: kind == 6)
        default: return .interrupted
        }
    }
}
#endif
