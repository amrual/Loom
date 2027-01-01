import LoomCore
import LoomGeometry

final class ScrollActions {
    weak var movingPage: LoomRustSession?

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
}
