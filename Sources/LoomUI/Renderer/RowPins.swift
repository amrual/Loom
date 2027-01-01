import Foundation
import LoomBridge
import LoomCore

final class RowPins {
    private static let parked: CGFloat = -100_000
    private weak var source: Screen?
    private let changes = LoomPinLayers()
    private weak var runtime: LoomRustSession?
    private var rendering = false
    private(set) var moved = false, motionRevision = 0

    private struct Revision: Equatable {
        let scroll, state, layout, rows: Int
        let source: UInt64

        init(_ page: Screen) {
            scroll = page.hostedPage?.scrollGeneration ?? -1
            source = scroll < 0 || page.runtime.dirty ? 0 : page.runtime.handle?.id ?? 0
            state = page.runtime.changeCount
            layout = page.runtime.layoutRevision
            rows = page.runtime.lazyListGeneration
        }
    }

    private var seen: Revision?
    var lags: Bool { source.map(Revision.init) != seen }
    private func observeScroll() {
        guard let source, !source.runtime.dirty, let page = source.hostedPage, let instance = changes.sourceScroll,
              let id = page.scrolls.first(where: { $0.instance == instance })?.identity,
              let scroll = source.runtime.projectedElement(instance: id) else { return }
        if let (previous, old) = page.pinScroll, previous == id, scroll.scrollOffset != old { _ = page.settle() }
        page.pinScroll = (id, scroll.scrollOffset)
    }

    func beginFrame() -> Bool {
        observeScroll()
        moved = false
        return lags || source == nil && changes.source != 0 || changes.release != nil
    }

    func follow(_ source: Screen?) {
        guard self.source !== source else { return }
        self.source?.hostedPage?.pinScroll = nil
        (self.source, seen) = (source, nil)
        changes.holding = false
        changes.release = nil
    }

    func hold() {
        changes.release = nil
        changes.holding = true
        seen = nil
    }

    func letGo(duration: Double, timing: LoomTiming) {
        if changes.holding { changes.release = (duration, timing) }
        changes.holding = false
    }

    func render(_ session: LoomRustSession, _ draw: (LoomPinLayers?) -> Bool) -> Bool {
        guard !rendering else { return draw(nil) }
        runtime = session
        moved = false
        if let source, source.runtime.dirty, let root = (session.delegate as? Screen)?.frameRoot,
           source.frameRoot === root, source.frameNumber &+ 1 == root.frameNumber {
            seen = nil
            changes.source = source.runtime.handle?.id ?? 0
        } else {
            seen = source.map(Revision.init)
            guard source != nil || changes.source != 0 else { return draw(nil) }
            changes.source = seen?.source ?? 0
        }
        let previous = changes.sourceScroll
        rendering = true
        defer { rendering = false }
        guard draw(changes) else { return false }
        if previous != changes.sourceScroll { observeScroll() }
        moved = changes.changed
        if moved { motionRevision &+= 1 }
        changes.presented()
        return true
    }

    var awaitingPlacement: Bool { source != nil && changes.source != source?.runtime.handle?.id }

    func shift(of e: Element) -> CGFloat? {
        guard source != nil, e.style.hasRowPin, !rendering, let runtime,
              (runtime.delegate as? Screen)?.frameRoot?.drawing != true else { return nil }
        guard !awaitingPlacement, let id = runtime.projectedInstance(of: e),
              var reply = runtime.request([.string("presentation"), .int(Int(truncatingIfNeeded: id)), .int(0)], observing: true),
              let frame = reply.rect() else { return Self.parked }
        return frame.minY - e.frame.minY
    }
}

extension Screen {
    func pinRows(to source: Screen?) {
        painter.rowPins?.follow(source)
        requestHostFrame(188)
    }

    public func holdRowPins() { painter.rowPins?.hold() }

    public func releaseRowPins(duration: Double = 0, timing: LoomTiming = .named("easeOut")) {
        painter.rowPins?.letGo(duration: duration, timing: timing)
        requestHostFrame(189)
    }
}
