import CLoomBridge
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

public struct LoomSectionMotion: Equatable {
    public var duration: TimeInterval, timing: LoomStageTiming, shift: CGFloat?

    public init(duration: TimeInterval, timing: LoomStageTiming, shift: CGFloat? = nil) {
        self.duration = max(0, duration)
        self.timing = timing
        self.shift = shift.map { max(0, $0) }
    }
}

extension LoomNavigationStage {
    public static var standardHeaderMotion: LoomSectionMotion {
        LoomSectionMotion(duration: NavigationLayout.metrics.dimension("header"), timing: LoomStageTiming(name: LoomStageCurve(rawValue: NavigationLayout.metrics.layoutName("headerCurve"))))
    }
    public static var headerMotion = standardHeaderMotion

    public struct Header<View> {
        public let view: View, height: CGFloat, realHeight: CGFloat

        public init(view: View, height: CGFloat, realHeight: CGFloat) {
            self.view = view
            self.height = height
            self.realHeight = realHeight
        }
    }

    @discardableResult
    public func layoutHeaders<View: LoomHost>(_ headers: [Header<View>], x: CGFloat, width: CGFloat, place: (View, CGRect) -> Void) -> CGFloat {
        var rows = LoomHeaderStep()
        for header in headers {
            let view = header.view.stageView
            rows = loom_nav_header(rows.reserved, rows.bottom, header.height, header.realHeight, view.map { UInt64(UInt(bitPattern: ObjectIdentifier($0))) } ?? 0)
            if view?.superview !== self { attach(header.view) }
            place(header.view, CGRect(x: x, y: rows.top, width: width, height: header.realHeight))
            if rows.returns { view?.stopSliding() }
        }
        return rows.overflow
    }

    public func raiseHeaders<View: LoomHost>(_ headers: [Header<View>]) {
        for header in headers {
            insert(header.view, above: true, relativeTo: nil)
        }
    }

    public static var directionDidChange: Notification.Name { LoomInterfaceDirection.didChange }

    public static var rightToLeft: Bool {
        get { LoomInterfaceDirection.isRightToLeft }
        set { LoomInterfaceDirection.isRightToLeft = newValue }
    }

    public static func pageX(_ x: CGFloat, width: CGFloat, in containerWidth: CGFloat) -> CGFloat {
        NavigationLayout.pageX(x, width: width, in: containerWidth, rightToLeft: rightToLeft)
    }

    public static var sectionMotion: LoomSectionMotion?
}

public extension LoomNavigationStage {
    static func installLayoutTokens(_ tokens: [String: Int]) { NavigationLayout.install(tokens) }
}

extension LoomStageGeometry {
    func settling(base: TimeInterval, active: LoomPageMetrics = .init(), previous: LoomPageMetrics = .init()) -> (plan: LoomStackPlan, timing: LoomStageTiming?) {
        let section = LoomNavigationStage.sectionMotion
        let plan = loom_stack_plan(0, 0, LoomStackChange(
            stage: input, incoming: active.route, outgoing: previous.route, base: base,
            section: section?.duration ?? .nan, shift: section?.shift.map(Double.init) ?? .nan,
            from: 0, finger: .nan, push: false, attached: true))
        return (plan, section?.timing)
    }
}

extension LoomNavigationStage {
    public func logicalX(of page: LoomHost) -> CGFloat {
        Self.pageX(page.frame.minX, width: page.frame.width, in: frame.width)
    }

    func place(_ page: LoomHost, at x: CGFloat) {
        page.moveOnStage(to: CGPoint(x: Self.pageX(x, width: page.frame.width, in: frame.width), y: page.frame.minY))
    }

    func slide(_ page: LoomHost, to x: CGFloat, duration: TimeInterval, animated: Bool = true, curve: LoomStageCurve? = nil, timing: LoomStageTiming? = nil, completion: ((Bool) -> Void)? = nil) {
        Self.move(page, to: Self.pageX(x, width: page.frame.width, in: frame.width), duration: duration, animated: animated, curve: curve, timing: timing, completion: completion)
    }

    package func transition<View: LoomHost>(isPush: Bool, incoming: LoomPage<View>, outgoing: LoomPage<View>, plan: LoomStackPlan, timing: LoomStageTiming?, commit: () -> Void, updateHeaders: () -> Void, outgoingFinished: @escaping (Bool) -> Void, incomingFinished: @escaping (Bool) -> Void) {
        if plan.incoming_backdrop >= 0 { incoming.backdrop.stageOpacity = plan.incoming_backdrop }
        if plan.outgoing_backdrop >= 0 { outgoing.backdrop.stageOpacity = plan.outgoing_backdrop }
        commit()

        func completion(_ page: LoomPage<View>, _ finish: @escaping (Bool) -> Void) -> (Bool) -> Void {
            guard !page.opaque, let layer = underlay(in: page.view) else { return finish }
            return { [weak layer] finished in
                layer?.removeFromSuperlayer()
                finish(finished)
            }
        }
        let arrive = completion(incoming, incomingFinished), leave = completion(outgoing, outgoingFinished)
        if plan.parks_first { place(incoming.view, at: plan.incoming_from) }
        let reveal = prepareTransition(to: incoming.view, from: outgoing.view, isPush: isPush, updateHeaders: updateHeaders)

        LoomStageTransaction.begin()
        defer { reveal(); LoomStageTransaction.commit() }
        place(outgoing.view, at: plan.outgoing_from)
        if !plan.parks_first { place(incoming.view, at: plan.incoming_from) }
        func fadeBackdrop(_ page: LoomPage<View>) {
            Self.fade(page.backdrop, to: plan.alpha, duration: plan.fade_duration, animated: true, curve: nil, timing: timing)
        }
        if plan.fades_incoming { fadeBackdrop(incoming) }
        slide(outgoing.view, to: plan.outgoing_to, duration: plan.duration, timing: timing, completion: leave)
        slide(incoming.view, to: plan.incoming_to, duration: plan.duration, timing: timing, completion: arrive)
        if !plan.fades_incoming { fadeBackdrop(outgoing) }
    }
}

public final class LoomSwipeBack {
    private var underlays: [() -> Void] = []

    public func removeUnderlays() {
        let remove = underlays
        underlays.removeAll()
        remove.forEach { $0() }
    }

    public func begin<View: LoomHost>(on stage: LoomNavigationStage, active: LoomPage<View>, previous: LoomPage<View>) {
        stage.insert(previous.view, above: false, relativeTo: active.view)
        removeUnderlays()
        for page in [previous, active] where !page.opaque {
            if let layer = stage.underlay(in: page.view) { underlays.append { [weak layer] in layer?.removeFromSuperlayer() } }
        }
    }

    public func update(on stage: LoomNavigationStage, delta: CGFloat, geometry: LoomStageGeometry, active: LoomHost, activeMetrics: LoomPageMetrics, previous: LoomHost, previousMetrics: LoomPageMetrics) -> CGFloat {
        let frame = loom_stack_swipe(geometry.input, activeMetrics.route, previousMetrics.route, LoomNavigationStage.sectionMotion?.shift.map(Double.init) ?? .nan, delta)
        stage.place(active, at: frame.active)
        stage.place(previous, at: frame.previous)
        active.stageOpacity = frame.opacity
        #if LOOM_PORTABLE
        stage.drag = (ObjectIdentifier(active), ObjectIdentifier(previous), geometry.width, CGFloat(frame.travelled), CGFloat(frame.active_rest), CGFloat(frame.previous_rest) - previousMetrics.insetLeft, CGFloat(frame.previous_rest), NavigationLayout.depth, activeMetrics.fullSlide)
        #endif
        return frame.travelled
    }

    public func cancel(on stage: LoomNavigationStage, geometry: LoomStageGeometry, active: LoomHost, activeMetrics: LoomPageMetrics, previous: LoomHost, previousMetrics: LoomPageMetrics, duration: TimeInterval, curve: LoomStageCurve?, animated: Bool, previousStillHidden: @escaping () -> Bool) {
        let (plan, timing) = geometry.settling(base: duration, active: activeMetrics, previous: previousMetrics)
        stage.slide(active, to: plan.incoming_to, duration: plan.duration, animated: animated, curve: curve, timing: timing)
        LoomNavigationStage.fade(active, to: plan.alpha, duration: plan.fade_duration, animated: animated, curve: .easeOut, timing: timing)
        stage.slide(previous, to: plan.outgoing_to, duration: plan.duration, animated: animated, curve: curve, timing: timing, completion: { [weak self, weak previous] completed in
            guard completed else { return }
            self?.removeUnderlays()
            if plan.covers, previousStillHidden() { previous?.removeFromSuperview() }
        })
    }
}
