import CLoomBridge
import Foundation
import LoomCore

public struct LoomSwipeTracker: Equatable {
    public enum Direction: Equatable { case back, forward }
    public enum Phase: UInt8, Equatable { case began = 1, changed, committed, cancelled }

    private var state: LoomSwipeUpdate
    public var direction: Direction { state.back ? .back : .forward }
    public var distance: CGFloat { state.distance }
    public var velocity: CGFloat { state.velocity }
    public var phase: Phase { Phase(rawValue: state.phase) ?? .cancelled }
    public var moved: Bool { state.moved }

    public static func == (a: Self, b: Self) -> Bool {
        (a.direction, a.phase) == (b.direction, b.phase) && (a.distance, a.velocity, a.state.time) == (b.distance, b.velocity, b.state.time)
    }

    private static func read(_ x: CGFloat, y: CGFloat = 0, phase: LoomEventPhase = .began, time: TimeInterval = 0, inverted: Bool = true, rightToLeft: Bool = false) -> LoomSwipeUpdate {
        loom_nav_advance(.init(), UInt64(phase.rawValue), x, y, time, inverted, rightToLeft, 0, false)
    }

    public static func fingerDelta(scrollingDeltaX: CGFloat, inverted: Bool, rightToLeft: Bool) -> CGFloat {
        read(scrollingDeltaX, inverted: inverted, rightToLeft: rightToLeft).finger
    }

    public static func isConsumed<Node: AnyObject>(at point: CGPoint, startingAt hit: Node?, parent: KeyPath<Node, Node?>) -> Bool {
        guard let hit else { return false }
        return sequence(first: hit, next: { $0[keyPath: parent] }).contains {
            ($0 as? LoomHorizontalScrollConsumer)?.consumesHorizontalScroll(atWindowPoint: point) == true
        }
    }

    public static func begins(scrollingDeltaX: CGFloat, scrollingDeltaY: CGFloat) -> Bool {
        read(scrollingDeltaX, y: scrollingDeltaY).starts
    }

    public init(fingerDelta: CGFloat, at time: TimeInterval) {
        state = Self.read(fingerDelta, time: time)
    }

    public init?(_ event: LoomInputEvent, inverted: Bool) {
        guard event.eventKind == .scroll else { return nil }
        state = Self.read(event.scrollingDeltaX, y: event.scrollingDeltaY, phase: event.eventPhase, time: event.timestamp, inverted: inverted, rightToLeft: LoomNavigationStage.rightToLeft)
        guard state.starts else { return nil }
    }

    public func advanced(by event: LoomInputEvent?, inverted: Bool, width: CGFloat, flings: Bool) -> Self? {
        let scroll = event?.eventKind == .scroll ? event : nil
        return advanced(scroll?.eventPhase, x: scroll?.scrollingDeltaX ?? 0, y: scroll?.scrollingDeltaY ?? 0, time: scroll?.timestamp ?? 0, inverted: inverted, rightToLeft: LoomNavigationStage.rightToLeft, width: width, flings: flings)
    }

    private func advanced(_ phase: LoomEventPhase?, x: CGFloat = 0, y: CGFloat = 0, time: TimeInterval, inverted: Bool = true, rightToLeft: Bool = false, width: CGFloat = 0, flings: Bool = false) -> Self? {
        var result = self
        result.state = loom_nav_advance(state, UInt64(phase?.rawValue ?? .max), x, y, time, inverted, rightToLeft, width, flings)
        return result.state.phase == 0 ? nil : result
    }

    public mutating func track(fingerDelta: CGFloat, at time: TimeInterval) {
        self = advanced(.changed, x: fingerDelta, time: time) ?? self
    }

    package mutating func resume(_ position: CGFloat, velocity: CGFloat, time: TimeInterval) {
        (state.distance, state.velocity, state.time, state.phase, state.moved) = (position, velocity, time, Phase.changed.rawValue, true)
    }

    public mutating func settle(at available: CGFloat) {
        if phase == .began || phase == .changed { state.distance = available }
    }

    public func ending(width: CGFloat, at time: TimeInterval, cancelled: Bool, flings: Bool) -> Self {
        advanced(cancelled ? .cancelled : .ended, time: time, width: width, flings: flings) ?? self
    }
}
