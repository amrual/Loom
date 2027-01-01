import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
import LoomCoreAnimation
import LoomGeometry

public final class LoomNavigationController<Screen: AnyObject> {
    public let stage: LoomNavigationStage
    public private(set) var screens: [Screen]
    public private(set) var displayed: Screen
    public var previous: Screen? { screens.dropLast().last }
    private var isLocked = false
    public var locked: Bool {
        get { isLocked }
        set {
            displayed = known[stack.use { loom_stack_lock($0, newValue) }] ?? displayed
            isLocked = newValue
            forgetDeparted()
        }
    }
    private let swipe = LoomSwipeBack()
    private var interaction: (active: LoomPage<LoomHost>, previous: LoomPage<LoomHost>)? {
        didSet {
            #if LOOM_PORTABLE
            stage.drag = nil
            #endif
        }
    }
    public var onDisplay: ((Screen) -> Void)?

    private var focus = ScreenFocus()
    private let stack: LoomBridgeObject
    private var known: [UInt64: Screen]
    private var departing: UInt64 = 0

    public init(root: Screen) {
        screens = [root]
        displayed = root
        known = [Self.id(root): root]
        stage = LoomNavigationStage(frame: .zero)
        stack = try! LoomBridgeObject(loom_stack_insert(0, Self.id(root), 0, nil, 0).state)
    }

    private static func id(_ screen: Screen) -> UInt64 { UInt64(UInt(bitPattern: ObjectIdentifier(screen))) }

    @discardableResult
    package func change(_ screens: Screen..., with call: (_ stack: UInt64, _ id: (Screen) -> UInt64, _ left: inout [UInt64], _ room: Int) -> LoomStackOutcome) -> (outcome: LoomStackOutcome, removed: [Screen]) {
        for screen in screens { known[Self.id(screen)] = screen }
        var left = [UInt64](repeating: 0, count: self.screens.count + 2)
        let outcome = stack.use { call($0, Self.id, &left, left.count) }
        let before = self.screens
        self.screens = left.prefix(outcome.count).compactMap { known[$0] }
        let kept = Set(left.prefix(outcome.count))
        let removed = before.filter { !kept.contains(Self.id($0)) }
        for screen in removed { forgetFocus(for: screen) }
        forgetDeparted()
        return (outcome, removed)
    }

    package func screen(_ id: UInt64) -> Screen? { known[id] }

    private func forgetDeparted() {
        let kept = Set((screens + [displayed]).map(Self.id))
        known = known.filter { kept.contains($0.key) }
    }

    public func setRoot(_ screen: Screen) {
        if let root = screens.first, root !== screen { remove(root) }
        insert(screen, at: 0)
    }

    public func insert(_ screen: Screen, at index: Int) {
        change(screen) { loom_stack_insert($0, $1(screen), index, &$2, $3) }
    }

    @discardableResult
    public func remove(_ screen: Screen) -> Bool {
        !change(screen) { loom_stack_remove($0, $1(screen), 0, false, &$2, $3) }.removed.isEmpty
    }

    public func push(_ screen: Screen) { insert(screen, at: .max) }

    @discardableResult
    public func pop() -> Screen? { change { stack, _, left, room in loom_stack_back(stack, 0, 0, false, false, false, false, &left, room) }.removed.first }

    @discardableResult
    public func popToRoot() -> [Screen] { change { stack, _, left, room in loom_stack_keep(stack, 1, &left, room) }.removed }

    public func beginSwipe<View: LoomHost>(active: LoomPage<View>, previous: LoomPage<View>, distanceThreshold: Bool) {
        locked = true
        stage.swipeBackUsesDistanceThreshold = distanceThreshold
        interaction = (active.hosted, previous.hosted)
        swipe.begin(on: stage, active: active, previous: previous)
    }

    public func trackSwipe(_ delta: CGFloat, geometry: LoomStageGeometry) -> CGFloat {
        guard let pair = interaction else { return 0 }
        return swipe.update(on: stage, delta: delta, geometry: geometry, active: pair.active.view, activeMetrics: pair.active.metrics,
                            previous: pair.previous.view, previousMetrics: pair.previous.metrics)
    }

    public func cancelSwipe(geometry: LoomStageGeometry, duration: TimeInterval, curve: LoomStageCurve?, animated: Bool) {
        guard let pair = interaction else { return }
        interaction = nil
        locked = false
        let hidden = previous
        swipe.cancel(on: stage, geometry: geometry, active: pair.active.view, activeMetrics: pair.active.metrics,
                     previous: pair.previous.view, previousMetrics: pair.previous.metrics, duration: duration, curve: curve,
                     animated: animated, previousStillHidden: { [weak self, weak hidden] in self?.displayed !== hidden })
    }

    public var interactiveX: CGFloat? { interaction.map { stage.logicalX(of: $0.previous.view) } }

    package func departure(animated: Bool, keeps: Bool, previousKeeps: Bool) -> LoomStackDeparture {
        LoomStackDeparture(rawValue: stack.use { loom_stack_finish($0, departing, animated, keeps, previousKeeps).departure }) ?? .stay
    }

    public func display<View: LoomHost>(_ screen: Screen, page: LoomPage<View>, replacing outgoing: LoomPage<View>?, push: Bool,
                                        geometry: LoomStageGeometry, duration: TimeInterval, interactiveX: CGFloat?,
                                        updateHeaders: () -> Void, departed: @escaping () -> Void, arrived: @escaping () -> Void,
                                        cleanup: @escaping () -> Void) {
        #if LOOM_PORTABLE
        if outgoing?.view.stageView?.isSliding == true { LoomHostMotion.advance(to: LoomHostMotion.now()) }
        #endif
        known[Self.id(screen)] = screen
        let section = LoomNavigationStage.sectionMotion
        let outgoingX = outgoing.map { stage.logicalX(of: $0.view) } ?? 0
        let plan = stack.use { loom_stack_plan($0, Self.id(screen), LoomStackChange(
            stage: geometry.input, incoming: page.metrics.route, outgoing: (outgoing?.metrics ?? page.metrics).route,
            base: duration, section: section?.duration ?? .nan, shift: section?.shift.map(Double.init) ?? .nan,
            from: outgoingX, finger: interactiveX.map(Double.init) ?? .nan, push: push, attached: page.view.isPlaced)) }
        let turn = plan.turn
        isLocked = true
        let commit = {
            self.known[Self.id(screen)] = screen
            self.displayed = screen
            self.onDisplay?(screen)
        }
        let leave = { [weak self] in
            self?.departing = turn
            departed()
        }
        let finish = { [weak self] in
            defer { cleanup() }
            guard let self, self.stack.use({ loom_stack_finish($0, turn, false, false, false).current }) else { return }
            arrived()
            self.isLocked = self.stack.use { loom_stack_unlock($0, turn) }
            self.forgetDeparted()
        }
        defer { if interaction != nil { interaction = nil; swipe.removeUnderlays() } }
        guard let outgoing else {
            stage.attach(page.view)
            commit()
            leave()
            finish()
            updateHeaders()
            return
        }
        stage.transition(isPush: push, incoming: page, outgoing: outgoing, plan: plan, timing: section?.timing, commit: commit,
                         updateHeaders: updateHeaders, outgoingFinished: { [weak self] _ in if let self, self.stack.use({ loom_stack_finish($0, turn, false, false, false).left }) { leave() } }, incomingFinished: { _ in finish() })
    }

    public func rememberFocus(for screen: Screen, in page: LoomHost, window: LoomHostWindow) {
        focus.remember(LoomFocusReturn(window.focusTarget, host: window.focusedHost), for: screen, page: page)
    }

    public func forgetFocus(for screen: Screen) { focus.forget(screen) }

    public func restoreFocus(for screen: Screen, in page: LoomHost, window: LoomHostWindow, over usual: LoomFocusTarget?) {
        guard let field = focus.take(for: screen, page: page, in: window) else { return }
        let chosen = window.focusTarget !== usual && LoomFocusReturn(window.focusTarget, host: window.focusedHost).isField(of: page)
        if !chosen { _ = window.focus(field) }
    }
}

package enum LoomStackDeparture: UInt8 {
    case release, detach, stay
}
