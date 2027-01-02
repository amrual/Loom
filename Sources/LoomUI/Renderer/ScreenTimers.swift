import CLoomHost
import Foundation
import LoomCore

extension Screen {
    var keepsTimers: Bool { runtime.keepsTimers }
    var clockHoldsTimers: Bool { painter.isFixture || GlassHost.capturing }

    var isAttached: Bool {
        if RenderWindows.all.contains(where: { $0.screen === self }) { return true }
        guard let hosting, let root = hosting.parent.runtime.root else { return false }
        return (hosting.element === root || hosting.element.isDescendant(of: root)) && hosting.parent.isAttached
    }

    func timer(_ kind: LoomTimerKind, _ seconds: Double, _ fire: @escaping () -> Void) -> () -> Void {
        guard !clockHoldsTimers else { return clock.timer(kind, seconds, fire) }
        let source = DispatchSource.makeTimerSource(), deadline = runtime.due
        bell = (false, fire)
        source.schedule(deadline: .now() + max(seconds, isRinging ? 1.0 / 60 : 0), leeway: .milliseconds(1))
        source.setEventHandler { [weak self] in
            DispatchQueue.main.async { self?.ring(deadline) }
            loom_host_signal()
        }
        source.resume()
        return { [weak self] in
            source.cancel()
            self?.bell = nil
        }
    }

    func advanceTimers(to elapsed: Double) {
        guard let bell, bell.rang || elapsed >= runtime.due else { return }
        isRinging = true
        bell.fire()
        clock.worked?()
        isRinging = false
    }

    private func ring(_ deadline: Double) {
        guard bell != nil, runtime.due == deadline else { return }
        bell?.rang = true
        let root = frameRoot ?? self, window = RenderWindows.holding(root)
        window.perform {
            if keepsTimers { return advanceTimers(to: deadline) }
            if isDrawn(with: root) { window.isOccluded ? redraw(261) : advanceTimers(to: deadline) }
        }
    }
}

public enum LeftTimers {
    private struct Timed {
        weak var screen: Screen?
        var wasAttached: Bool
    }

    private static var timed: [Timed] = []

    static func follow(_ screen: Screen) {
        timed.removeAll { $0.screen == nil || $0.screen === screen }
        if !screen.keepsTimers { timed.append(Timed(screen: screen, wasAttached: screen.isAttached)) }
    }

    public static func stop() {
        guard !timed.isEmpty else { return }
        timed = timed.compactMap { entry in
            guard let screen = entry.screen else { return nil }
            if screen.isAttached { return Timed(screen: screen, wasAttached: true) }
            guard entry.wasAttached else { return entry }
            screen.runtime.cancelScheduledActions()
            return nil
        }
    }
}
