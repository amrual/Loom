import CLoomBridge
import Foundation
import LoomCore

extension LoomTextEditor {
    public func select(_ range: NSRange) {
        unmark()
        setSelection(range, user: true)
    }

    public var caretIsUpstream: Bool { isUpstream(at: head) && lines.places(NSRange(location: head, length: 0), upstream: true).isSoftStart }

    private func isUpstream(at index: Int) -> Bool { positions.pose.isUpstream && head == index }

    func movement(for name: String) -> LoomEditorPose? {
        let height = view.map { $0.bounds.intersection($0.visibleRect).height } ?? viewport?.height ?? 0
        return lines.target(name, from: positions.pose, height: height)
    }

    func move(to pose: LoomEditorPose) {
        let current = selection
        positions.pose = pose
        positions = loom_editor_follow(positions, .move, .init(), .init(), 0, length, -1, false)
        finishSelection(from: current, user: true)
    }

    func setSelection(_ range: NSRange, user: Bool) {
        let current = selection
        positions = loom_editor_follow(positions, .select, range.checking, .init(), 0, length, -1, false)
        finishSelection(from: current, user: user)
    }

    func finishSelection(from current: NSRange, user: Bool) {
        if user {
            applySelectionFilter(from: current)
            breakUndoCoalescing()
            updateTypingAttributes()
        }
        selectionDidChange()
    }

    func applySelectionFilter(from current: NSRange) {
        guard let selectionFilter, composition == nil else { return }
        let filtered = selectionFilter(selection, current)
        positions = loom_editor_follow(positions, .filter, filtered.checking, .init(), 0, length, -1, false)
    }

    func wordRange(at index: Int) -> NSRange {
        guard length > 0 else { return NSRange(location: 0, length: 0) }
        return lines.word(at: min(index, length - 1))
    }

    private func shown(_ rect: CGRect) -> CGRect { rect.offsetBy(dx: textInset.width, dy: textOriginY) }

    public func caretRect(at index: Int) -> CGRect {
        shown(lines.caret(at: min(max(0, index), length), upstream: isUpstream(at: index)))
    }

    func hit(_ point: CGPoint) -> LoomEditorHit { lines.hit(CGPoint(x: point.x - textInset.width, y: point.y - textOriginY)) }

    public func index(at point: CGPoint) -> Int { hit(point).index }

    public func rect(for proposedRange: NSRange) -> (rect: CGRect, range: NSRange)? {
        guard proposedRange.location != NSNotFound else { return nil }
        let range = clamp(proposedRange)
        if range.length == 0 { return (caretRect(at: range.location), range) }
        guard let first = lines.places(range).segments.first else {
            return (caretRect(at: range.location), NSRange(location: range.location, length: 0))
        }
        return (shown(first.box), NSIntersectionRange(first.range, range))
    }

    func accessibilityLines() -> [NSRange] {
        var ranges = lines.rows.map(\.row)
        if ranges.isEmpty || lines.lastEmptyLine.height > 0 { ranges.append(NSRange(location: length, length: 0)) }
        return ranges
    }

    public func accessibilityRange(at point: CGPoint) -> NSRange {
        var touch = LoomEditorTouch()
        touch.phase = .character
        touch.given = hit(point)
        let result = loom_editor_hit(lines.session, point.x, point.y, touch)
        return NSRange(location: result.start, length: result.length)
    }

    public func accessibilityRect(for range: NSRange) -> CGRect {
        let clamped = clamp(range)
        let union = lines.places(clamped).segments.reduce(CGRect.null) { $0.union($1.box) }
        return union.isNull ? caretRect(at: clamped.location) : shown(union)
    }

    func selectionRects() -> [CGRect] { selection.length > 0 ? lines.places(selection).bands.map(shown) : [] }

    func pointInSelection(_ point: CGPoint) -> Bool { selectionRects().contains { $0.contains(point) } }
}
