import CLoomHost
import HostInput

final class HostWebEngine {
    static let shared = HostWebEngine()

    private struct Open { weak var page: HostWebPage? }

    private var pages: [UInt32: Open] = [:]

    func start(_ helper: String) -> Bool {
        loom_webkit_start(helper) { event in
            if event.kind == .waiting { HostMainQueue.async { loom_webkit_receive() } }
            return HostWebEngine.shared.pages[event.page]?.page?.receive(event) ?? false
        }
    }

    func open(_ page: HostWebPage, _ options: [String: Any]) -> UInt32 {
        let id = HostWebText.json(options).map { loom_webkit_open($0) } ?? 0
        if id != 0 { pages[id] = Open(page: page) }
        return id
    }

    func close(_ page: UInt32) {
        loom_webkit_close(page)
        pages.removeValue(forKey: page)
    }

    @discardableResult
    func send(_ action: String, page: UInt32 = 0, ticket: UInt32 = 0, _ values: [String: Any] = [:]) -> Bool {
        HostWebText.json(values).map { loom_webkit_send(page, action, ticket, $0) } ?? false
    }
}
