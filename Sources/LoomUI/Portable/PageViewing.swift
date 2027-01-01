import Foundation
import LoomApp
import LoomBridge
import LoomCore

package final class LoomPageViewState {
    var awaited: (id: String, flash: Bool)?
    package init() {}
}

package protocol LoomPageViewing: LoomPageHolder, LoomRuntimeDelegate {
    var state: LoomPageViewState { get }
    var isRightToLeftLayout: Bool { get }
    func present(appearance changed: Bool)
    func updateNow()
    func flashReveal(_ frame: CGRect)
}

package extension LoomPageViewing {
    func interactiveRegion(at point: CGPoint) -> (id: String, frame: CGRect)? {
        guard self.page?.closed == false, let page = session.handle, var hit = page.observe([.string("tap"), .double(point.x), .double(point.y)]),
              let key = hit.integer(8), hit.integer(4) != nil, hit.double() != nil, hit.double() != nil, let frame = hit.rect(),
              var name = page.observe([.string("elementName"), .int(Int(truncatingIfNeeded: key))]), let id = name.text(), !id.isEmpty else { return nil }
        return (id, frame)
    }

    func revealWhenReady(id: String, flash: Bool) {
        state.awaited = (id, flash)
        DispatchQueue.main.async { [weak self] in self?.revealAwaited() }
    }
    private func revealAwaited() {
        guard let next = state.awaited else { return }
        state.awaited = nil
        updateNow()
        if !reveal(id: next.id, animated: true, flash: next.flash), state.awaited == nil { state.awaited = next }
    }
    func measurePage(in size: CGSize) -> CGSize {
        let limits = [size.width, size.height].map { LoomApp.Value.double($0.isFinite ? $0 : -1) }
        var reply = session.handle?.observe([.string("measure")] + limits + [surface[7], .double(text.scale), .double(1), .bool(isRightToLeftLayout)])
        return reply?.size() ?? .zero
    }
    func revealMinimalWhenReady(id: String, edge: String, previous: String?) {
        guard let edge = LoomRevealEdge(rawValue: edge) else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self, page?.closed == false else { return }
            updateNow()
            guard let handle = session.handle else { return }
            if handle.enqueueScroll(id, kind: edge == .top ? 5 : 6, anchor: previous ?? "", animated: !reducedMotion) { present(appearance: false) }
        }
    }

    func reveal(id: String, animated: Bool, flash: Bool) -> Bool {
        guard !id.isEmpty, page?.closed == false, let handle = session.handle,
              handle.enqueueScroll(id, kind: 4, value: text.scale, animated: animated && !reducedMotion) else { return false }
        present(appearance: false)
        guard session.handle === handle, let frame = handle.pageRect(id, true, false) else { return false }
        if flash { flashReveal(frame) }
        return true
    }

    func requestScroll(_ request: LoomScrollRequest) {
        guard page?.closed == false, let handle = session.handle else { return }
        let taken = request.enqueue { handle.enqueueScroll($0, kind: $1, anchor: $2, value: $3, animated: $4 && !reducedMotion, duration: $5) }
        if taken { loomRuntimeNeedsFlush(session) }
    }
}
