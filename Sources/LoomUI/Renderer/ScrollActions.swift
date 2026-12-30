import CLoomBridge
import CLoomHost
import LoomCore
import LoomGeometry

final class ScrollActions {
    private weak var movingPage: LoomRustSession?
    private var requests: [LoomScrollRequest] = []

    func install(in libraries: LoomLibraries, for document: Document) -> LoomLibraries {
        guard document.functions.contains(where: { LoomScrollRequest.actions[$0] != nil }) else { return libraries }
        let result = LoomLibraries().merged(with: libraries)
        for (name, parse) in LoomScrollRequest.actions where document.functions.contains(name) {
            result.implementAction(name) { [weak self] args, _ in
                guard let self, let request = parse(args) else { return }
                self.requests.append(request)
                requestHostFrame(262)
            }
        }
        return result
    }

    var isIdle: Bool { requests.isEmpty }

    func cancel(_ scroll: Element, keyedOnly: Bool = false) {
        if let movingPage, let id = scroll.scrollInstance {
            movingPage.dirty = true
            _ = movingPage.request([.string("scrollFlight"), .int(Int(truncatingIfNeeded: id)), .bool(keyedOnly)], observing: true)
        }
    }

    func glide(_ scroll: Element, by step: CGFloat, animated: Bool, in screen: Screen) {
        let page = screen.runtime
        guard let id = scroll.scrollInstance, page.request([.string("scrollFlight"), .int(Int(truncatingIfNeeded: id)), .double(step), .bool(animated)], observing: true) != nil else { return }
        screen.painter.scrolled = (scroll, screen.clock.now)
        if animated { movingPage = page } else { _ = page.adoptFrames(page, placed: true) }
    }

    func submit(_ screen: Screen) {
        guard !requests.isEmpty, let page = screen.runtime.pageSession, let handle = page.handle else { return }
        let pending = requests
        requests.removeAll()
        screen.finishOpening()
        for request in pending where request.submit(to: handle.id, queues: true).taken {
            movingPage = page
            page.dirty = true
        }
    }
}
