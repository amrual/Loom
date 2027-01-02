import CLoomBridge
import Foundation
import LoomCore

private final class LoomSectionSlotSource {
    weak var sections: LoomSections?
}

public final class LoomSections {
    public static let settleDuration: TimeInterval = LoomPagingState.settleDuration

    public let view: LoomChromePage
    public var selectedIndex: Int { pages.selected }
    public var onSelect: ((Int) -> Void)?
    public var onPosition: ((CGFloat, Bool) -> Void)?
    public var canPage: ((CGPoint) -> Bool)?
    public var preparePage: ((Int) -> Void)?
    public var requestSelection: ((Int) -> Void)?
    public var routesWheelExternally = false
    public var onPageDetach: ((Int) -> Void)?

    let host: Host
    private(set) var pages: SectionPages
    let hostsContent: Bool
    private var renderedSlots: [String] = []
    private var paging = LoomPaging()
    private var monitor: LoomEventMonitor?
    private var laidOutRightToLeft = false

    private init(frame: CGRect, pages: SectionPages, contents: [LoomPlatformView?]?) {
        self.pages = pages
        host = Host(contents ?? Array(repeating: nil, count: pages.count))
        hostsContent = contents == nil
        let source = LoomSectionSlotSource()
#if LOOM_PORTABLE
        view = LoomView(document: LoomPlans.sections, frame: frame, media: { element, _ in source.sections.flatMap { $0.pages.index(ofSlot: element.image).flatMap($0.host.slot) } }, trust: .app)
#else
        view = LoomMacPageView.chrome(LoomPlans.sections, context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame, media: { element, _ in source.sections.flatMap { $0.pages.index(ofSlot: element.image).flatMap($0.host.slot) } })
#endif
        source.sections = self
        view.adoptLayer(true)
        view.backgroundToken = "clear"
        view.showOverflow()
        view.autoresizesSubviews = false
        view.acceptsFocus = false
        configurePlatformHost()
        view.onFrameSizeChange = { [weak self] _, _ in self?.layoutPages() }
        view.onHostLayout = { [weak self] in self?.followLayoutDirection() }
        view.onWindowWillChange = { [weak self] _ in self?.windowWillChange() }
        view.onWindowChange = { [weak self] change in
            guard case .attachment = change else { return }
            self?.windowDidChange()
        }
        laidOutRightToLeft = rightToLeft
        attach(selectedIndex)
        LoomPlatformView.liveSections.insert(self)
    }

    deinit { monitor?.cancel() }

    public var frame: CGRect { view.frame }
    public var bounds: CGRect { view.bounds }
    public var count: Int { host.contents.count }

    func followLayoutDirection() {
        guard laidOutRightToLeft != rightToLeft else { return }
        laidOutRightToLeft = rightToLeft
        paging.reset()
        pages.order.forEach(host.stop)
        settle(to: selectedIndex, animated: false)
    }

    public func isAttached(_ index: Int) -> Bool { pages.isAttached(index) }

    private func render() {
        let order = pages.order
        let slots = order.compactMap { host.hasContent($0) ? pages.slot($0) : nil }
        guard slots != renderedSlots else { return }
        renderedSlots = slots
        host.mount(order, in: view) {
            view.runtime.set("view", .record(["pages": .list(slots.map { .record(["slot": .string($0)]) })]))
            view.updateNow()
        }
    }

    private func windowWillChange() {
        monitor?.cancel()
        monitor = nil
        let interrupted = paging.isPaging
        paging.reset()
        if interrupted { settle(to: selectedIndex, animated: false) }
    }

    private func windowDidChange() {
        guard !routesWheelExternally, isInWindow, monitor == nil else { return }
        monitor = LoomPlatformView.input.monitor([.scroll]) { [weak self] event in
            guard let self, self.isOwnWindow(event.eventWindow) else { return false }
            return self.handleScrollEvent(event)
        }
    }

    func pageFrame(_ index: Int) -> CGRect { pages.frame(of: index, size: bounds.size, rightToLeft: rightToLeft) }

    private func layoutPages() {
        for index in pages.order where pages.placement(of: index) == .page { host.show(index, in: pageFrame(index)) }
    }

    public func cancelPaging() {
        paging.reset()
        catchSettle()
        settle(to: selectedIndex, animated: false)
    }

    public func reset(count: Int, selected: Int) {
        pages.interrupt()
        paging.reset()
        pages.center()
        for i in pages.order { detach(i) }
        pages.restart(count: count, selected: selected)
        host.contents = Array(repeating: nil, count: pages.count)
        attach(selectedIndex)
    }

    private func attach(_ index: Int, parked: Bool = false) {
        guard !pages.isAttached(index) else { return }
        preparePage?(index)
        host.contents[index]?.frame = parked ? bounds : pageFrame(index)
        host.contents[index]?.alphaValue = parked ? 0 : 1
        pages.attach(index, parked: parked)
        render()
    }

    private func detach(_ index: Int) {
        guard pages.isAttached(index) else { return }
        pages.detach(index)
        host.stop(index)
        render()
        onPageDetach?(index)
    }

    public func select(_ index: Int, animated: Bool) {
        guard pages.contains(index), index != selectedIndex else { return }
        paging.reset()
        catchSettle()
        for i in pages.others where i != index { detach(i) }
        attach(index)
        settle(to: index, animated: animated)
    }

    private func catchSettle() {
        pages.catchSettle(at: host.settlingX(selectedIndex), rightToLeft: rightToLeft)
        pages.order.forEach(host.stop)
        pages.distant.forEach(detach)
        layoutPages()
    }

    private func settle(to target: Int, animated: Bool, speed: Double = 0) {
        let current = pages.beginSettle()
        layoutPages()
        if pages.select(target) {
            attach(target)
            onSelect?(target)
        }
        pages.center()
        onPosition?(CGFloat(target), animated)
        guard animated else {
            layoutPages()
            pages.others.forEach(detach)
            return
        }
        let finish: (Bool) -> Void = { [weak self] _ in
            guard let self, self.pages.generation == current else { return }
            self.pages.others.forEach(self.detach)
        }
        host.releaseSpeed = speed
        LoomLayerTransaction.begin()
        if !host.hasContent(target) { LoomLayerTransaction.onCompletion { finish(true) } }
        for i in pages.order where i != target { host.move(i, to: pageFrame(i).origin) }
        host.move(target, to: pageFrame(target).origin, completion: finish)
        LoomLayerTransaction.commit()
    }

    @discardableResult
    public func handleScrollEvent(_ event: LoomInputEvent) -> Bool {
        let phase = event.eventPhase
        let width = paging.isPaging && phase.contains(.ended) ? bounds.width : 0
        let frame = LoomPagingFrame(selected: Int64(selectedIndex), count: Int64(pages.count), offset: pages.offset, width: width,
                                    disabled: false, rtl: rightToLeft, sections: true, hasVelocity: false, velocity: 0)
        let (consumed, step) = paging.handle(event, inverted: LoomPlatformView.isScrollInverted, frame: frame, phase: phase) { _ in
            guard let p = pointInView(routesWheelExternally ? event.locationInWindow : nil), bounds.contains(p) else { return false }
            return canPage?(p) ?? true
        }
        switch step {
        case .none: break
        case let .begin(delta):
            catchSettle()
            track(CGFloat(delta))
        case let .track(delta): track(CGFloat(delta))
        case .cancel: settle(to: selectedIndex, animated: true)
        case let .release(velocity, target):
            if target != selectedIndex, let requestSelection {
                requestSelection(target)
            } else {
                settle(to: target, animated: true, speed: velocity)
            }
        }
        return consumed
    }

    private func track(_ delta: CGFloat) {
        let width = bounds.width
        guard width > 0 else { return }
        if let neighbor = pages.track(delta, width: width) {
            attach(neighbor, parked: true)
            return
        }
        LoomLayerTransaction.still { layoutPages() }
        onPosition?(pages.position(width: width), false)
    }
}

extension LoomSections {
    final class Host {
        var contents: [LoomPlatformView?]
        var explicitRightToLeft: Bool?
        var releaseSpeed = 0.0

        init(_ contents: [LoomPlatformView?]) { self.contents = contents }

        func hasContent(_ index: Int) -> Bool { contents[index] != nil }

        func slot(_ index: Int) -> LoomNativeControl? { contents[index].map(LoomSplitSlot.init) }

        func mount(_ order: [Int], in view: LoomPlatformView, update: () -> Void) {
            let mounted = Set(view.subviews.map(ObjectIdentifier.init))
            update()
            let stack = order.compactMap { contents[$0] }.filter { $0.superview === view }
            for mount in SectionPages.mounts(stack.map { mounted.contains(ObjectIdentifier($0)) }) {
                view.addSubview(stack[mount.page], positioned: .below, relativeTo: stack[mount.above])
            }
        }

        func show(_ index: Int, in frame: CGRect) {
            guard let content = contents[index] else { return }
            content.alphaValue = 1
            if content.frame != frame { content.frame = frame }
        }
    }

    public convenience init(frame: CGRect, pages: [LoomPlatformView], selected: Int = 0) {
        precondition(!pages.isEmpty)
        self.init(frame: frame, pages: SectionPages(count: pages.count, selected: selected), contents: pages)
    }

    public convenience init(frame: CGRect, count: Int, selected: Int = 0) {
        self.init(frame: frame, pages: SectionPages(count: count, selected: selected), contents: nil)
    }

    public static func hosting(_ view: LoomPlatformView) -> LoomSections? {
        LoomPlatformView.liveSections.live.first { $0.view === view }
    }

    var rightToLeft: Bool { host.explicitRightToLeft ?? LoomPlatformView.interfaceRightToLeft }
    var isInWindow: Bool { view.window != nil }
    func isOwnWindow(_ window: LoomHostWindow?) -> Bool { window === view.window }

    func pointInView(_ point: CGPoint?) -> CGPoint? {
        guard let window = view.window else { return nil }
        return view.convert(point ?? window.mouseLocationOutsideOfEventStream, from: nil)
    }

    public func content(at index: Int) -> LoomPlatformView? {
        host.contents.indices.contains(index) ? host.contents[index] : nil
    }

    public func setContent(_ content: LoomPlatformView?, at index: Int) {
        guard hostsContent, host.contents.indices.contains(index) else { return }
        let previous = host.contents[index]
        guard previous !== content else { return }
        host.contents[index] = content
        pages.replaceContent(at: index)
        let placement = pages.placement(of: index)
        if let content {
            content.removeFromSuperview()
            content.frame = placement == .page ? pageFrame(index) : CGRect(origin: .zero, size: bounds.size)
            content.alphaValue = placement == .parked ? 0 : 1
            if placement != .detached, let previous { host.preservePositionAnimation(from: previous, to: content) }
        }
        if pages.isAttached(index) { render() }
    }
}
