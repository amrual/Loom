import Foundation
import LoomCore
import LoomNavigation

private let drawerPlan = LoomTokenPlan(LoomPlans.drawer)

public struct LoomDrawerMotion: Equatable {
    let curve: String?
    let milliseconds: Double?
    public let duration: TimeInterval
    let timing: LoomTiming
    public var enter: LoomStageTiming { timing.function }

    public static func named(_ curve: String?, milliseconds: Double? = nil) -> LoomDrawerMotion {
        let motion = drawerPlan.evaluate("motion", [curve.map(Value.string) ?? .null, milliseconds.map(Value.double) ?? .null])
        return LoomDrawerMotion(curve: curve, milliseconds: milliseconds, duration: motion["duration"]?.asFiniteDouble ?? 0,
                                timing: LoomTiming.parse(motion["enter"]) ?? .named("easeOut"))
    }

    public func move(_ host: LoomHost, to frame: CGRect) {
        host.move(to: frame, duration: duration, timing: enter)
    }
}

extension LoomPlatformView {
    static var liveDrawers = LoomWeakSet<LoomDrawer>()
}

private final class LoomDrawerSource {
    weak var drawer: LoomDrawer?
    var presented: LoomDrawer?
}

public final class LoomDrawer {
    public let view: LoomChromePage
    public private(set) var content: any LoomPageView
    public let motion: LoomDrawerMotion
    public var maximumPanelWidth: CGFloat { get { number("maximumWidth") } set { set("maximumWidth", .double(Double(newValue))) } }
    public var minimumGap: CGFloat { get { number("gap") } set { set("gap", .double(Double(newValue))) } }
    public var scrimOpacity: CGFloat { get { number("dim") } set { set("dim", .double(Double(newValue))) } }
    public var rightToLeft: Bool { get { flag("rtl") } set { set("rtl", .bool(newValue)) } }
    public var onDismiss: (() -> Void)?
    public static var reducesMotion: () -> Bool = { LoomPlatformView.input.reducesMotion }
    public var isClosing: Bool { flag("closing") }
    public var panelFrame: CGRect { content.frame }
    private var keyMonitor: LoomEventMonitor?
    private let source = LoomDrawerSource()

    public init(content: any LoomPageView, motion: LoomDrawerMotion = .named(nil)) {
        self.content = content
        self.motion = motion
        let source = self.source
        let state: [String: Value] = ["curve": motion.curve.map(Value.string) ?? .null, "milliseconds": motion.milliseconds.map(Value.double) ?? .null, "rtl": .bool(LoomPlatformView.interfaceRightToLeft)]
#if LOOM_PORTABLE
        view = LoomView(document: LoomPlans.drawer, initialState: state, frame: .zero, media: { _, _ in source.drawer.map { LoomViewSlot($0.content) } }, trust: .app, rendersInitially: false)
#else
        view = LoomMacPageView.chrome(LoomPlans.drawer, context: LoomUIContext(theme: .light, localize: { $0 }), state: state, media: { _, _ in source.drawer.map { LoomViewSlot($0.content) } })
#endif
        source.drawer = self
        view.wantsLayer = true
        view.backgroundToken = "clear"
        view.autoresizingMask = [.width, .height]
        view.acceptsFocus = false
        view.hostHitTest = { [weak self] _, fallback in self?.isClosing == true ? nil : fallback() }
        view.onHostPrimaryPointer = { [weak self] event, point in self?.pointer(event, at: point) ?? false }
        view.onEmit = { [weak self] _, _ in self?.leave() }
        view.onWindowChange = { [weak self] change in
            guard case let .attachment(window) = change else { return }
            self?.attached(window != nil)
        }
        LoomPlatformView.liveDrawers.insert(self)
    }

    deinit {
        keyMonitor?.cancel()
    }

    public static func hosting(_ view: LoomPlatformView) -> LoomDrawer? {
        LoomPlatformView.liveDrawers.live.first { $0.view === view }
    }

    private func number(_ slot: String) -> CGFloat { CGFloat(view.runtime.value(of: slot)?.asFiniteDouble ?? 0) }
    private func flag(_ slot: String) -> Bool { view.runtime.value(of: slot) == .bool(true) }

    private func set(_ slot: String, _ value: Value) {
        view.runtime.set(slot, value)
        view.needsLayout = true
    }

    private func send(_ event: String, _ arguments: Value...) {
        view.runtime.set("still", .bool(LoomDrawer.reducesMotion()))
        _ = view.runtime.handle(event, arguments)
        guard view.superview != nil else { return }
        view.updateNow()
        #if LOOM_PORTABLE
        _ = view.surface.preparePage(scale: view.window?.backingScaleFactor ?? 1)
        #endif
    }

    public func present(in parent: LoomPlatformView) {
        LoomPlatformView.liveDrawers.live.filter { $0 !== self && $0.view.superview === parent }.forEach { $0.removeImmediately() }
        source.presented = self
        view.frame = parent.bounds
        parent.addSubview(view)
        send("place")
        #if LOOM_PORTABLE
        content.stopSliding()
        #else
        content.layer?.removeAnimation(forKey: "position")
        #endif
        content.layoutSubtreeIfNeeded()
        send("open")
    }

    public func replaceContent(_ next: any LoomPageView) {
        guard next !== content else { return }
        content = next
        send("replace")
    }

    public func dismiss() { send("close") }

    public func removeImmediately() { send("remove") }

    private func pointer(_ event: LoomPlatformEvent, at point: CGPoint) -> Bool {
        switch event.eventKind {
        case .primaryDown: send("press", .double(Double(point.x)))
        case .primaryDragged: view.nextResponder?.mouseDragged(with: event)
        case .primaryUp: view.nextResponder?.mouseUp(with: event)
        default: return false
        }
        return true
    }

    func consumesKey(_ event: LoomInputEvent) -> Bool {
        send("typed", .int(Int(event.keyCode)), .bool(event.eventModifiers.contains(.command)), .bool(view.window != nil && event.eventWindow === view.window))
        return flag("consumed")
    }

    private func attached(_ isAttached: Bool) {
        if !isAttached {
            keyMonitor?.cancel()
            keyMonitor = nil
            if isClosing, source.presented != nil { leave() }
        } else if keyMonitor == nil {
            keyMonitor = LoomPlatformView.input.monitor([.keyDown]) { [weak self] in self?.consumesKey($0) ?? false }
        }
    }

    private func leave() {
        let callback = onDismiss
        onDismiss = nil
        source.presented = nil
        view.removeFromSuperview()
        callback?()
    }
}
