import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public final class HostSessionBus: LinuxSessionHost {
    public static let shared = HostSessionBus()
    private static let services: [LinuxSessionService] = [.login, .screenSaver, .display]

    private let observers = HostEventObservers<LinuxSessionChange>()
    private let replies = HostReplies<(UInt64, Int32, Int32)>()

    private init() {}

    public func observe(_ handler: @escaping (LinuxSessionChange) -> Void) -> PlatformObservation {
        let observation = observers.add(handler)
        loom_session_observe { kind, id, first, second in HostSessionBus.shared.receive(kind, id: id, first, second) }
        return observation
    }

    public func readLoginSession(_ reply: @escaping ([String: Bool]?) -> Void) {
        read(0) { active, locked in reply(["Active": active, "LockedHint": locked].compactMapValues(Self.flag)) }
    }

    public func readScreenSaver(_ reply: @escaping (Bool?) -> Void) {
        read(1) { isActive, _ in reply(Self.flag(isActive)) }
    }

    public func readPowerSaveMode(_ reply: @escaping (Int32?) -> Void) {
        read(2) { mode, _ in reply(mode) }
    }

    public func inhibitSleep(_ reply: @escaping (PlatformObservation?) -> Void) {
        ask(loom_session_delay_sleep) { id, isHeld, _ in
            reply(isHeld == 1 ? PlatformBlockObservation { loom_session_allow_sleep(id) } : nil)
        }
    }

    private static func flag(_ value: Int32) -> Bool? { value < 0 ? nil : value == 1 }

    private func read(_ service: UInt32, reply: @escaping (Int32, Int32) -> Void) {
        ask({ loom_session_read($0, service) }) { reply($1, $2) }
    }

    private func ask(_ call: (UInt64) -> Bool, reply: @escaping (UInt64, Int32, Int32) -> Void) {
        let number = replies.add(reply), id = UInt64(number)
        if !call(id) { replies.answer(number, (id, -1, -1)) }
    }

    private func receive(_ kind: UInt32, id: UInt64, _ first: Int32, _ second: Int32) {
        let change: LinuxSessionChange
        switch kind {
        case 0: change = .owner(Self.services[Int(id)], isRunning: first == 1)
        case 1: change = .properties(Self.services[Int(id)], changed: [], invalidated: ["Active", "LockedHint", "PowerSaveMode"])
        case 2: change = .prepareForSleep(first == 1)
        case 3: change = .screenSaver(first == 1)
        default: return replies.answer(UInt32(truncatingIfNeeded: id), (id, first, second))
        }
        observers.notify(change)
    }
}
