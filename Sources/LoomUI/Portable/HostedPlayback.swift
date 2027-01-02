import Foundation
import LoomCore

struct LoomHostedStarts {
    static let minimumRemaining: CGFloat = 0.25
    let dwell: Double
    private let now: Double
    private(set) var budget: Int

    init(dwell: Double, budget: Int, clock: () -> Double) {
        self.dwell = dwell
        self.budget = dwell > 0 ? budget : .max
        now = dwell > 0 ? clock() : 0
    }

    mutating func admits(since: inout Double, leaves: Bool) -> Bool {
        if since == 0 { since = now }
        guard now - since >= dwell, budget > 0, !leaves else { return false }
        budget -= 1
        return true
    }

    static func leaves(_ rect: CGRect, visible: CGRect, velocity: CGPoint) -> Bool {
        var remaining = CGFloat.greatestFiniteMagnitude
        if velocity.y > 0 { remaining = min(remaining, (rect.maxY - visible.minY) / velocity.y) }
        if velocity.y < 0 { remaining = min(remaining, (visible.maxY - rect.minY) / -velocity.y) }
        if velocity.x > 0 { remaining = min(remaining, (rect.maxX - visible.minX) / velocity.x) }
        if velocity.x < 0 { remaining = min(remaining, (visible.maxX - rect.minX) / -velocity.x) }
        return remaining < minimumRemaining
    }
}

extension LoomPlatformWindow {
    var isForeground: Bool { isKeyWindow || !canBecomeKey }
}

enum LoomHostedPlayback {
    static func area(_ visible: CGRect, playing: Bool) -> CGRect {
        playing ? visible.insetBy(dx: -visible.width * 0.5, dy: -max(200, visible.height * 0.5)) : visible
    }

    static func shows(_ target: Element, in visible: CGRect, rect: (Element) -> CGRect) -> Bool {
        guard !target.style.hidden else { return false }
        var visible = visible
        var ancestor = target.layoutParent
        while let parent = ancestor {
            if parent.style.hidden { return false }
            if parent.kind.isScroll {
                visible = visible.intersection(rect(parent))
                if visible.isEmpty { return false }
            }
            ancestor = parent.layoutParent
        }
        return FlatLevels.overlaps(rect(target), visible)
    }

    static func attachedContent<Layer: AnyObject>(of layer: Layer, to root: Layer, parent: (Layer) -> Layer?, isHidden: (Layer) -> Bool, isContent: (Layer) -> Bool) -> Layer? {
        var content: Layer?
        var current: Layer? = layer
        while let layer = current {
            if layer === root { return content ?? root }
            if isHidden(layer) { return nil }
            if content == nil, isContent(layer) { content = layer }
            current = parent(layer)
        }
        return nil
    }

    static func visibleAncestor(of element: Element, id: String) -> Element? {
        var candidate = element.parent
        while let current = candidate, current.style.id != id { candidate = current.parent }
        return candidate
    }
}

final class LoomHostedPace {
    static let hold = 0.15
    static let lead = 0.2
    static let dwell = 0.08
    static let startsPerPass = 4

    var isOn = false
    var follower: Int?
    var retries = false
    private(set) var velocity = CGPoint.zero
    private var offset: CGPoint?
    private var time = -Double.infinity

    func note(_ next: CGPoint, at now: Double) {
        guard next != offset else { return }
        if let offset, now - time < Self.hold {
            let interval = max(CGFloat(now - time), 0.004)
            velocity = CGPoint(x: (velocity.x + (next.x - offset.x) / interval) / 2, y: (velocity.y + (next.y - offset.y) / interval) / 2)
        } else {
            velocity = .zero
        }
        (offset, time) = (next, now)
    }

    func starts(in visible: CGRect, at now: Double) -> LoomHostedStarts {
        guard isOn, now - time < Self.hold else { return LoomHostedStarts(dwell: 0, budget: .max) { now } }
        let outruns = hypot(velocity.x, velocity.y) * CGFloat(Self.dwell + Self.lead) > max(visible.width, visible.height)
        return LoomHostedStarts(dwell: Self.dwell, budget: outruns ? 0 : Self.startsPerPass) { now }
    }
}
