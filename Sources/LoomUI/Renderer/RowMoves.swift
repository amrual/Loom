import Foundation
import LoomCore

final class RowMoves {
    private struct Run {
        let from: CGFloat
        let start: Double
        let duration: Double
        let curve: LoomTimingCurve

        func isRunning(at time: Double) -> Bool { duration > 0 && time - start < duration }

        func value(to end: CGFloat, at time: Double) -> CGFloat? {
            isRunning(at: time) ? end + (from - end) * CGFloat(1 - curve.value(at: max(0, time - start) / duration)) : nil
        }
    }

    private typealias Move = (link: ElementLink, slide: (offset: CGPoint, run: Run)?, fade: Run?, clip: Run?)

    private var moves: [ObjectIdentifier: Move] = [:]
    private static let fade = LoomTimingCurve(.named("easeOut"))

    var isEmpty: Bool { moves.isEmpty }

    func add(_ e: Element, offset: CGPoint?, fades: Bool, height: CGFloat?, duration: Double, curve: String, at time: Double) {
        let id = ObjectIdentifier(e), known = moves[id].flatMap { $0.link.element === e ? $0 : nil }, timing = LoomTimingCurve(LoomTiming.parse(.string(curve)) ?? .named(curve))
        func run(from value: CGFloat, _ curve: LoomTimingCurve) -> Run { Run(from: value, start: time, duration: duration, curve: curve) }
        var slide = known?.slide, fade = known?.fade, clip = known?.clip
        if let offset { slide = max(abs(offset.x), abs(offset.y)) > 0.25 ? (offset, run(from: 1, timing)) : nil }
        if fades { fade = run(from: 0, Self.fade) }
        if let height { clip = run(from: height, timing) }
        moves[id] = slide == nil && fade == nil && clip == nil ? nil : (link: e.link, slide: slide, fade: fade, clip: clip)
    }

    func cancelEntrance(of element: Element) {
        element.forEachInSubtree { e in
            let id = ObjectIdentifier(e)
            if moves[id]?.link.element === e { moves[id] = nil }
        }
    }

    func removeSettled(at time: Double) {
        guard !isEmpty else { return }
        moves = moves.filter { _, move in
            move.link.element != nil && (move.slide?.run.isRunning(at: time) == true || move.fade?.isRunning(at: time) == true || move.clip?.isRunning(at: time) == true)
        }
    }

    func pose(of e: Element, at time: Double) -> (shift: CGPoint, opacity: Double, height: CGFloat?)? {
        guard !moves.isEmpty, let move = moves[ObjectIdentifier(e)], move.link.element === e else { return nil }
        let shift = move.slide.flatMap { slide in slide.run.value(to: 0, at: time).map { CGPoint(x: slide.offset.x * $0, y: slide.offset.y * $0) } }, opacity = move.fade?.value(to: 1, at: time), height = move.clip?.value(to: e.frame.height, at: time)
        return shift == nil && opacity == nil && height == nil ? nil : (shift ?? .zero, Double(opacity ?? 1), height)
    }
}

extension Screen {
    public func shownFrame(of row: Element) -> (frame: CGRect, isClipped: Bool) {
        wakeHostedPage()
        let frame = window(row).bounds(CGRect(origin: .zero, size: row.frame.size)), height = painter.rowMoves.pose(of: row, at: clock.now)?.height, shift = rowShift(of: row)
        return (CGRect(x: frame.minX + shift.x, y: frame.minY + shift.y, width: frame.width, height: height ?? frame.height), height != nil)
    }

    public func rowShift(of element: Element) -> CGPoint {
        let moves = painter.rowMoves, now = clock.now
        guard !moves.isEmpty else { return .zero }
        return Self.chain(element).lazy.compactMap { moves.pose(of: $0, at: now)?.shift }.reduce(CGPoint.zero) { CGPoint(x: $0.x + $1.x, y: $0.y + $1.y) }
    }

    public func movesItself(_ element: Element) -> Bool { movingParts([element]).contains(ObjectIdentifier(element)) }

    public func movingParts(_ parts: [Element]) -> Set<ObjectIdentifier> {
        if drawsRustPage { return hostedPage?.movingParts(parts) ?? [] }
        return []
    }

    public func moveRow(_ row: Element, by offset: CGPoint?, fades: Bool, from height: CGFloat?, duration: Double, curve: String) {
        let now = clock.now
        painter.rowMoves.add(row, offset: offset, fades: fades, height: height, duration: duration, curve: curve, at: now)
        if drawsRustPage { hostedPage?.slide(row, by: offset, fades: fades, from: height, duration: duration, curve: curve, at: now) }
        if !painter.rowMoves.isEmpty { requestHostFrame(185) }
    }

    public func ghost(of row: Element) -> AnyObject? {
        if drawsRustPage { return hostedPage?.ghost(of: row) }
        return nil
    }

    public func removeGhosts(_ ids: Set<AnyHashable>) {
        hostedPage?.removeGhosts(ids)
    }

    public func fade(_ ghost: AnyObject, as id: AnyHashable, in frame: CGRect, duration: Double) {
        guard let ghost = ghost as? RustHostedPage.RowGhost else { return }
        hostedPage?.fade(ghost, as: id, at: frame.origin, duration: duration, start: clock.now)
        requestHostFrame(186)
    }
}
