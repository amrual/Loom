import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public final class HostNotificationBus: DesktopNotificationBus {
    private static let lock = NSLock()
    private static var connected: HostNotificationBus?

    private let lock = NSLock()
    private let sending = NSLock()
    private var names: [String] = []
    private let questions = HostReplies<[String]?>()
    private let replies = HostReplies<UInt32?>()
    private let observers = HostEventObservers<DesktopNotificationSignal>()

    private init() {}

    public static func connect() -> HostNotificationBus? {
        lock.withLock {
            if let connected { return connected }
            let bus = HostNotificationBus()
            connected = bus
            guard loom_notifications_connect({ kind, id, code, text in
                HostNotificationBus.connected?.receive(kind, id: id, code: code, text: String(cString: text))
            }) else {
                connected = nil
                return nil
            }
            return bus
        }
    }

    public func observe(_ handler: @escaping (DesktopNotificationSignal) -> Void) -> PlatformObservation {
        observers.add(handler)
    }

    public func capabilities(_ reply: @escaping ([String]?) -> Void) {
        let id = questions.add(reply)
        if !loom_notifications_capabilities(id) { questions.answer(id, nil) }
    }

    public func notify(_ call: DesktopNotificationCall, replaces: UInt32, reply: @escaping (UInt32?) -> Void) {
        let id = replies.add(reply)
        let sent = sending.withLock {
            for index in stride(from: 0, to: call.actions.count - 1, by: 2) { loom_notifications_action(call.actions[index], call.actions[index + 1]) }
            for (name, hint) in call.hints {
                switch hint {
                case let .string(text): loom_notifications_text(name, text)
                case let .flag(on): loom_notifications_flag(name, on)
                }
            }
            loom_notifications_text("desktop-entry", HostLauncher.applicationID())
            return loom_notifications_send(id, replaces, call.summary, call.body)
        }
        if !sent { replies.answer(id, nil) }
    }

    public func close(id: UInt32) { loom_notifications_close(id) }

    private func receive(_ kind: UInt32, id: UInt32, code: UInt32, text: String) {
        switch kind {
        case 1:
            lock.withLock { names.append(text) }
        case 2:
            let names = lock.withLock {
                defer { self.names = [] }
                return self.names
            }
            questions.answer(id, code == 1 ? names : nil)
        case 3:
            replies.answer(id, code == 0 ? nil : code)
        case 4:
            observers.notify(.closed(id))
        case 5:
            observers.notify(.invoked(id, action: text))
        case 6:
            observers.notify(.replied(id, text: text))
        case 7:
            observers.notify(.serverChanged)
        default:
            let (questions, replies) = (questions.removeAll(), replies.removeAll())
            questions.forEach { $0(nil) }
            replies.forEach { $0(nil) }
            observers.notify(.serverChanged)
        }
    }
}
