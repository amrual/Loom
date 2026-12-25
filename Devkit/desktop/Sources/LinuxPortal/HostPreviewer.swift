import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

final class HostPreviewer: LinuxPreviewerBus {
    private static let lock = NSLock()
    private static var connected: HostPreviewer?

    private let calls = DispatchQueue(label: "loom.previewer")
    private let observers = HostEventObservers<Bool>()

    static func connect() -> HostPreviewer? {
        lock.withLock {
            if let connected { return connected }
            guard loom_previewer_connect({ isVisible in HostPreviewer.lock.withLock { HostPreviewer.connected }?.observers.notify(isVisible) }) else { return nil }
            connected = HostPreviewer()
            return connected
        }
    }

    func showPreview(uri: String, reply: @escaping (Bool) -> Void) {
        calls.async { reply(loom_previewer_show(uri)) }
    }

    func hidePreview() -> Bool {
        calls.async { loom_previewer_hide() }
        return true
    }

    func observePreviewer(_ isVisible: @escaping (Bool) -> Void) -> PlatformObservation {
        observers.add(isVisible)
    }
}
