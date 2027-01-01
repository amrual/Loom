import CLoomHost
import Foundation
import LoomCore
import LoomUI

extension Screen {
    var pointerCursorKind: UInt32 { frontCursor ?? 0 }

    private var frontCursor: UInt32? { hoveredChild?.frontCursor ?? hoveredHolders.lazy.compactMap(\.frontCursor).first ?? shownCursor ?? nil }

    var tooltip: (text: String, at: CGPoint, palette: Palette)? {
        if !isUnderMenu, let tip = tooltips.current(in: runtime.root) { return (tip.text, placement.apply(tip.at), painter.palette) }
        return underPointer.lazy.filter(isNested).compactMap(\.tooltip).first ?? nested.values.lazy.compactMap(\.tooltip).first
    }

    func dismissTooltips() {
        tooltips.dismiss()
        underPointer.forEach { $0.dismissTooltips() }
    }

    func hideTooltips() {
        tooltips.dismiss()
        for child in nested.values { child.hideTooltips() }
    }

    func isNested(_ screen: Screen) -> Bool { screen.hostElement.map { nested[Painter.source($0)] === screen } == true }

    var underPointer: [Screen] { [hoveredChild].compactMap { $0 } + hoveredHolders }

    var screensToExit: [Screen] {
        guard let lastInputPath else { return underPointer }
        let current = underPointer
        return current + lastInputPath.filter { old in !current.contains { $0 === old } }
    }

    func forget(_ screens: [Screen]) {
        lastInputPath?.removeAll { old in screens.contains { $0 === old } }
        if screens.contains(where: { $0 === hoveredChild }) { hoveredChild = nil }
        hoveredHolders.removeAll { holder in screens.contains { $0 === holder } }
    }

    func holders(of child: Screen) -> [Screen] { sequence(first: child) { $0.holdingScreen?() }.dropFirst().filter(isNested) }

    func enterChild(_ child: Screen, at p: CGPoint) {
        let front = lastInputPath == nil ? hoveredChild : lastInputPath?.first
        let holders = holders(of: child), changed = hoveredChild !== child || front !== child
        exitChildren(at: p) { screen in screen !== child && !holders.contains { $0 === screen } }
        if changed { hover(nil, leavingAt: p) }
        (hoveredChild, hoveredHolders, childPointer) = (child, holders, p)
        if let front, holders.contains(where: { $0 === front }) { front.stopInput(at: front.local(p), whileScrolling: holdsWheel(front, at: p)) }
    }

    func hoverAround(_ p: CGPoint, cause: LoomHoverHandler.Cause? = .move) {
        for holder in hoveredHolders { holder.hover(holder.local(p), cause: cause, redraws: false) }
    }

    func lookAgain(at p: CGPoint?) {
        stirred = false
        if let p, usesWheelFrames, nested.isEmpty, hoveredChild == nil { return followCursor(p, scrolling: true) }
        let child = p.flatMap { self.child($0) }, holders = child.map(self.holders) ?? []
        if child !== hoveredChild || !holders.elementsEqual(hoveredHolders, by: ===) {
            let previous = underPointer
            if lastInputPath == nil { lastInputPath = previous }
            for old in previous where old !== child && (old === hoveredChild || !holders.contains(where: { $0 === old })) {
                old.lookAgain(at: nil)
            }
            (hoveredChild, hoveredHolders) = (child, holders)
        }
        if let child, let p {
            childPointer = p
            child.lookAgain(at: child.local(p))
            hoverAround(p, cause: nil)
        }
        hover(child == nil ? p : nil, cause: nil, redraws: false)
    }

    private var aimsTooltip: Bool { tooltips.isAimed || hoveredChild?.aimsTooltip == true }

    var isUnderMenu: Bool {
        LoomMenuPresenter.isShown && hostingView.map(LoomMenuWindow.holds) != true
    }

    private var isTooltipTaken: Bool {
        if isUnderMenu { return true }
        guard let parent, let place = parent.hoveredHolders.firstIndex(where: { $0 === self }) else { return false }
        return parent.underPointer.prefix(place + 1).contains(where: \.aimsTooltip)
    }

    var showsTooltip: Bool { !isTooltipTaken && painter.pressed == nil && gestures.drag?.active != true && !isLiftingRow }

    func aimTooltip(at p: CGPoint?, _ look: PageLook?, isActive: Bool = true) {
        let point = isActive && showsTooltip ? p : nil
        if point != nil, let tip = look?.tip, let hostedPage { return tooltips.aim(at: hostedPage, p, tip: tip) }
        tooltips.aim(at: point.flatMap(hostTooltip), p)
    }

    func exitChildren(at point: CGPoint?, where leaves: (Screen) -> Bool = { _ in true }) {
        let left = screensToExit.filter(leaves)
        lastInputPath = nil
        forget(left)
        for child in left {
            if let point, let host = child.hostElement, LoomLazyAnchor.isAttached(host, in: runtime) {
                child.exit(at: child.local(point), whileScrolling: holdsWheel(child, at: point))
            } else {
                child.exit()
            }
        }
    }

    public func exit(at point: CGPoint? = nil, whileScrolling: Bool = false) {
        stopInput(at: point, whileScrolling: whileScrolling)
        hover(nil, leavingAt: point)
    }

    private func stopInput(at point: CGPoint?, whileScrolling: Bool) {
        exitChildren(at: point)
        if !whileScrolling {
            endScrollRoute(.cancelled)
            scrollRouter.reset()
            endRustWheel(16)
            painter.swipes.lift(cancelled: true)
        }
        painter.leftPress = painter.pressed
    }

    func hoverAfterScroll(_ p: CGPoint) {
        if top.scrollingByTouch { return }
        if usesWheelFrames, nested.isEmpty, hoveredChild == nil {
            if parent?.hoveredHolders.contains(where: { $0 === self }) == true { parent?.movesUnderPointer = true }
            return followCursor(p, scrolling: true)
        }
        parent?.movesUnderPointer = true
        stirred = false
        if frameRoot?.drawing != true { drawnPlaces.2 = nil }
        if let parent, parent.hoveredChild !== self { return parent.pressedChild == nil && parent.hoveredHolders.contains { $0 === self } ? hover(p) : () }
        if let child = child(p) {
            if drawsRustPage { _ = hostedPage?.settle() }
            enterChild(child, at: p)
            let moved = movesUnderPointer
            child.hoverAfterScroll(child.local(p))
            movesUnderPointer = moved
            hoverAround(p, cause: .content)
        } else {
            exitChildren(at: p)
            hover(p)
        }
    }

    func pressSecondary(at p: CGPoint) {
        if !usesSecondary(at: p) { passSecondary() }
    }

    public func opensMenu(at p: CGPoint) -> Bool? {
        menuPoint = p
        return usesSecondary(at: p)
    }

    private func usesSecondary(at p: CGPoint) -> Bool {
        guard menu(p) else { return false }
        parent?.underPointer.filter { $0 !== self }.forEach { $0.painter.selection = nil }
        return true
    }

    private static weak var rightDragged: Screen?

    func startsRightDrag(at p: CGPoint) -> Bool {
        let begin: [Value] = [.int(17), .double(p.x), .double(p.y), .bool(true)]
        guard LoomHostPointerButtons.pressed & 1 == 0, (pagePointer(begin, p, 0) ?? 0) & 4 != 0 else { return false }
        hideTooltips()
        (Self.rightDragged, gestures.pressedPoint) = (self, p)
        return true
    }

    static func followsRightDrag(_ kind: UInt32, _ p: CGPoint, button: UInt32, modifiers: UInt32) -> Bool {
        guard let screen = rightDragged, kind == 0 && button != 1 || kind == 2 && button == 1 || kind == 4 else { return false }
        let ends = kind != 0 || button == 0, at = kind == 4 ? screen.gestures.pressedPoint : screen.fromWindow(p)
        (rightDragged, screen.gestures.pressedPoint) = (ends ? nil : screen, at)
        let flags = Int(pointerModifiers(modifiers).rawValue)
        _ = screen.pagePointer([.int(ends ? 19 : 18), .double(at.x), .double(at.y), .double(screen.dragThreshold), .int(flags)], at, modifiers)
        return !ends
    }

    private func fromWindow(_ p: CGPoint) -> CGPoint {
        parent.map { local($0.fromWindow(p)) } ?? hostingView?.convert(p, from: nil) ?? p
    }
}

extension Screen {
    public func scrollsContent(at p: CGPoint, wheel: Bool = false) -> Bool { scrollsAt(p) & (wheel ? 1 : 2) != 0 }

    public func scrolls(at p: CGPoint, isInScroll: Bool = false) -> Bool {
        let found = scrollsAt(p), scroll = isInScroll || found & 1 != 0
        if found & 12 != 0 { return found & 8 != 0 }
        return child(p).map { $0.scrolls(at: $0.local(p), isInScroll: scroll) } ?? scroll
    }

    private func scrollsAt(_ p: CGPoint) -> UInt8 {
        wakeForHit()
        var found = runtime.request([.string("scrollsAt"), .double(p.x), .double(p.y)], observing: true)
        return found?.byte() ?? 0
    }

    public func fingerTarget(at p: CGPoint, isInScroll: Bool) -> LoomHostFingerTarget {
        guard !showsMenu else { return .init() }
        if let child = child(p) { return child.fingerTarget(at: child.local(p), isInScroll: isInScroll || scrollsContent(at: p)) }
        return LoomHostFingerTarget(page: runtime.handle?.id ?? 0, x: p.x, y: p.y, in_scroll: isInScroll)
    }

    public func liftHeldRow() {
        if let pressedChild { return pressedChild.liftHeldRow() }
        guard rustHoldsRow, !isLiftingRow else { return }
        let p = gestures.pressedPoint
        hostedPointer([[.int(12), .double(p.x), .double(p.y), .bool(true), .bool(true)]], at: p, modifiers: 0)
        if isLiftingRow { clearRowPress() }
    }
}

struct PageLook {
    let flags: UInt8, cursor: UInt32?, color: Element?, content: Element?, tip: (UInt64, String)?

    init?(_ screen: Screen, at p: CGPoint) {
        if !screen.drawing { screen.finishOpening() }
        let runtime = screen.runtime
        guard var look = runtime.request([.string("pointer"), .double(p.x), .double(p.y), .bool(LoomView.buttonPointer)], observing: true),
              let flags = look.byte(), let kind = look.integer(4), let color = look.integer(8), let content = look.integer(8),
              let tip = look.integer(8), let text = look.text(), look.isAtEnd else { return nil }
        (self.flags, cursor, self.tip) = (flags, kind == UInt32.max ? nil : UInt32(kind), text.isEmpty ? nil : (tip, text))
        (self.color, self.content) = (runtime.projectedElement(instance: color), runtime.projectedElement(instance: content))
    }
}
