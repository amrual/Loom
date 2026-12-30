import CLoomHost
import Foundation

final class HostWebEngine {
    static let shared = HostWebEngine()

    private var pages: [UInt32: HostWebPage] = [:]
    private var lastPage: UInt32 = 0

    var latest: HostWebPage? { pages[lastPage] }

    func start(_ helper: String) -> Bool {
        loom_webkit_start(helper) { event in
            if event.kind == .waiting { return HostMainQueue.async { loom_webkit_receive() } }
            HostWebEngine.shared.pages[event.page]?.receive(event)
        }
    }

    func open(_ page: HostWebPage, _ options: [String: Any]) -> UInt32 {
        let id = Self.text(options).map { loom_webkit_open($0) } ?? 0
        if id != 0 { (pages[id], lastPage) = (page, id) }
        return id
    }

    func close(_ page: UInt32) {
        loom_webkit_close(page)
        pages.removeValue(forKey: page)
    }

    @discardableResult
    func send(_ action: String, page: UInt32 = 0, ticket: UInt32 = 0, _ values: [String: Any] = [:]) -> Bool {
        Self.text(values).map { loom_webkit_send(page, action, ticket, $0) } ?? false
    }

    private static func text(_ values: [String: Any]) -> String? {
        guard JSONSerialization.isValidJSONObject(values) else { return nil }
        return (try? JSONSerialization.data(withJSONObject: values)).map { String(decoding: $0, as: UTF8.self) }
    }
}
