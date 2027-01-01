#if LOOM_PORTABLE
import Foundation
import LoomApp; import LoomCore
import LoomCoreAnimation
import LoomNavigation

public protocol LoomWindowPresenter: AnyObject {
    func present(_ window: LoomPresentedWindow)
    func withdraw(_ window: LoomPresentedWindow)
    func hidesInTray(_ window: LoomPresentedWindow) -> Bool
    func activate(_ window: LoomPresentedWindow)
    func place(_ window: LoomPresentedWindow, _ frame: CGRect)
    func setFullScreen(_ window: LoomPresentedWindow, _ full: Bool)
    var hasKeyWindow: Bool { get }
    var supportsOnTop: Bool { get }
    func becameKey(_ window: LoomViewWindow)
    func setOnTop(_ window: LoomPresentedWindow, _ onTop: Bool)
    func limit(_ window: LoomPresentedWindow)
    func drag(_ window: LoomPresentedWindow)
}

public extension LoomWindowPresenter {
    func hidesInTray(_ window: LoomPresentedWindow) -> Bool { false }
    func activate(_ window: LoomPresentedWindow) {}
    var hasKeyWindow: Bool { true }
    var supportsOnTop: Bool { false }
    func becameKey(_ window: LoomViewWindow) {}
    func setOnTop(_ window: LoomPresentedWindow, _ onTop: Bool) {}
    func limit(_ window: LoomPresentedWindow) {}
    func drag(_ window: LoomPresentedWindow) {}
}

open class LoomPresentedWindow: LoomViewWindow {
    @_spi(LoomDesktop) public enum ResizeEnd { case pulled, carried, given }

    public static let willCloseNotification = Notification.Name("LoomPresentedWindowWillClose")
    public static weak var presenter: LoomWindowPresenter?

    public var name = "Window"
    public var minSize: CGSize {
        get { limits.minimum }
        set { limits.minimum = newValue }
    }
    public var ignoresMouseEvents = false { didSet { if ignoresMouseEvents != oldValue { LoomHostMotion.requestFrame(in: self, reason: 147) } } }
    public var closeInterceptor: (() -> Bool)?
    public var onToggleFullScreen: ((Bool) -> Void)?
    public var _canBecomeKey = true
    public private(set) var isShownFullScreen = false
    @_spi(LoomDesktop) public private(set) var isBecomingKey = false
    public var limits = LoomWindowLimits() { didSet { if limits != oldValue { Self.presenter?.limit(self) } } }
    public var isBorderless = false
    public var staysOnTop = false { didSet { if staysOnTop != oldValue { Self.presenter?.setOnTop(self, staysOnTop) } } }
    public var onFrameChange: (() -> Void)?
    public var onResizeEnd: (() -> Void)?
    private var settledFrame = CGRect.zero
    private var outerFrame: CGRect { CGRect(origin: origin, size: CGSize(width: frame.width, height: frame.height + root.frame.minY)) }
    private var heardFrame: CGRect?
    private var requests = 0
    private static let mostRequests = 2

    open func shownChanged(_ shown: Bool) {}
    open func fullScreenChanged(_ full: Bool) {}
    open func willClose() {}

    private func show(_ shown: Bool) {
        if shown, !isVisible { settle() }
        if shown != isVisible { inLiveResize = false }
        isVisible = shown
        shownChanged(shown)
        shown ? Self.presenter?.present(self) : Self.presenter?.withdraw(self)
    }

    open override func makeKeyAndOrderFront(_ sender: Any?) {
        isBecomingKey = canBecomeKey
        show(true)
        isBecomingKey = false
        guard canBecomeKey else { return }
        super.makeKeyAndOrderFront(sender)
        Self.presenter?.activate(self)
    }

    open override var isFullScreen: Bool? { super.isFullScreen ?? isShownFullScreen }
    open override var canBecomeKey: Bool { _canBecomeKey }
    open override func orderFrontRegardless() { show(true) }
    public func orderFront(_ sender: Any?) { show(true) }
    public func orderOut(_ sender: Any?) { show(false) }

    public func closeOrHide() { if Self.presenter?.hidesInTray(self) != true { close() } }

    open func close() {
        guard closeInterceptor?() != true else { return }
        announceClosing()
        show(false)
    }

    private func announceClosing() {
        willClose()
        NotificationCenter.default.post(name: Self.willCloseNotification, object: self)
    }

    public func toggleFullScreen(_ sender: Any?) {
        turned(fullScreen: !isShownFullScreen)
        Self.presenter?.setFullScreen(self, isShownFullScreen)
    }

    @_spi(LoomDesktop) public func turned(fullScreen: Bool) {
        guard fullScreen != isShownFullScreen else { return }
        isShownFullScreen = fullScreen
        onToggleFullScreen?(fullScreen)
        fullScreenChanged(fullScreen)
    }

    @_spi(LoomDesktop) public func closedBySystem() {
        guard isVisible else { return }
        announceClosing()
        isVisible = false
        shownChanged(false)
    }

    public func setFrame(_ frame: CGRect, display: Bool, animate: Bool = false) {
        heardFrame = heardFrame ?? self.frame
        self.frame = frame
        (settledFrame, requests) = (frame, 0)
        Self.presenter?.place(self, frame)
        tellFrame()
    }

    public func drag() { Self.presenter?.drag(self) }

    @_spi(LoomDesktop) public func settle() { settledFrame = outerFrame }

    @_spi(LoomDesktop) public func movedBySystem() {
        settle()
        tellFrame()
    }

    @_spi(LoomDesktop) public func resizedBySystem() { tellFrame() }

    @_spi(LoomDesktop) public func resizeEnded(_ end: ResizeEnd) {
        if end != .given { requests = 0 }
        let keeps = isShownFullScreen || requests == Self.mostRequests || !isBorderless && limits.isOnlyLeast
        let answers = requests > 0, frame = outerFrame, next = keeps ? frame : limits.settled(frame, from: end == .pulled ? settledFrame : nil)
        (settledFrame, requests) = (next, next.size == frame.size ? 0 : requests + 1)
        if requests > 0 { Self.presenter?.place(self, next) }
        if !answers { onResizeEnd?() }
    }

    private func tellFrame() {
        guard frame != heardFrame else { return }
        heardFrame = frame
        onFrameChange?()
    }

    open override func setFrameOrigin(_ origin: CGPoint) { setFrame(CGRect(origin: origin, size: frame.size), display: true) }
    public func slide(by offset: CGSize) { setFrame(frame.offsetBy(dx: offset.width, dy: offset.height), display: true) }

    public func fill(with content: LoomHostView) {
        root.subviews.forEach { $0.removeFromSuperview() }
        (content.frame, content.autoresizingMask) = (root.bounds, [.width, .height])
        root.addSubview(content)
    }
}

public final class LoomPopoverSurface {
    public enum Motion { case classic, reveal, bottomRight }

    private static let keys = ["popoverOpacity", "popoverPosition", "popoverScale", "popoverBounds", "popoverX", "popoverWidth"]
    private let view: LoomHostView
    private let shadow = LoomMenuShadowLayer(radius: 4, opacity: 0.3)
    private let shade: LoomLayerView
    private let tinted: Bool
    private let takesInput: Bool
    private let restore: () -> Void

    public init(_ host: LoomHost, in parent: LoomHost, frame: CGRect, corner: CGFloat, background: LoomColor) {
        let view = host.hostView ?? LoomHostView(frame: frame), old = (view.frame, view.autoresizingMask, view.cornerRadius, view.masksToBounds, view.backgroundColor, view.userInteractionEnabled)
        (self.view, shade) = (view, LoomLayerView(shadow))
        (tinted, takesInput) = (view.backgroundColor.alpha == 0, view.userInteractionEnabled)
        restore = { (view.frame, view.autoresizingMask, view.cornerRadius, view.masksToBounds, view.backgroundColor, view.userInteractionEnabled) = old }
        (view.autoresizingMask, view.masksToBounds) = ([], true)
        tint(background)
        move(to: frame, corner: corner)
        for part in [shade, view] { parent.hostView?.addSubview(part) }
    }

    public func move(to frame: CGRect, corner: CGFloat) {
        (view.frame, view.cornerRadius, shade.frame) = (frame, corner, frame)
        shadow.update(roundedRect: shade.bounds, cornerRadius: corner)
    }

    public func tint(_ background: LoomColor) { if tinted { view.backgroundColor = background } }

    public func appear(_ motion: Motion, from source: CGRect, of owner: LoomHost, completion: @escaping (Bool) -> Void) {
        guard let owner = owner.hostView, let parent = view.superview, let layer = view.layer else { return completion(true) }
        let frame = view.frame, bounds = layer.bounds, anchor = layer.anchorPoint
        view.userInteractionEnabled = takesInput
        if motion == .bottomRight {
            let corner = CGRect(x: bounds.width * 0.5, y: bounds.height * 0.7, width: bounds.width * 0.5, height: bounds.height * 0.3)
            let part = LoomLayerPart(showing: corner, of: bounds, anchor: anchor), reveal = { LoomCurve.timed(.bezier(0, 0.55, 0.45, 1), duration: $0, delay: 0) }
            show(part.across, on: layer, reveal(0.12), bounds: "popoverWidth", position: "popoverX")
            show(part.down, on: layer, reveal(0.18), bounds: "popoverBounds", position: "popoverPosition")
            layer.apply(reveal(0.06), keyPath: "opacity", from: 0, to: 1, key: "popoverOpacity")
            shadow.apply(reveal(0.2), keyPath: "opacity", from: 0, to: 1, completion: completion)
            return
        }
        let start = owner.convert(source, to: parent), fade = LoomCurve.timed(.named("easeOut"), duration: 0.2, delay: 0)
        shadow.apply(fade, keyPath: "opacity", from: 0, to: 1)
        if motion == .reveal {
            let part = LoomLayerPart(showing: start.offsetBy(dx: -frame.minX, dy: -frame.minY), of: bounds, anchor: anchor)
            return show(part, on: layer, .spring(response: 0.25, bounce: 0), bounds: "popoverBounds", position: "popoverPosition", completion: completion)
        }
        let spring = LoomCurve.spring(response: 0.4, bounce: 0), scale: CGFloat = 0.1, middle = CGPoint(x: start.midX, y: start.midY)
        for (part, position, size) in [(layer, "popoverPosition", "popoverScale"), (shadow, "position", "transform.scale")] {
            let offset = LoomLayerPart.offset(centering: frame, on: middle, scale: scale, anchor: part.anchorPoint)
            part.apply(spring, keyPath: "position", from: offset, to: CGPoint.zero, key: position, additive: true)
            part.apply(spring, keyPath: "transform.scale", from: scale, to: 1, key: size)
        }
        layer.apply(fade, keyPath: "opacity", from: 0, to: 1, key: "popoverOpacity", completion: completion)
    }

    private func show(_ part: LoomLayerPart, on layer: SimpleLayer, _ curve: LoomCurve, bounds: String, position: String, completion: ((Bool) -> Void)? = nil) {
        layer.apply(curve, keyPath: "position", from: part.position, to: CGPoint.zero, key: position, additive: true)
        layer.apply(curve, keyPath: "bounds", from: part.bounds, to: CGRect.zero, key: bounds, additive: true, completion: completion)
    }

    public func fade(completion: @escaping () -> Void) {
        let curve = LoomCurve.timed(.named("easeOut"), duration: 0.15, delay: 0)
        view.userInteractionEnabled = false
        shadow.apply(curve, keyPath: "opacity", to: 0, removeOnCompletion: false)
        guard let layer = view.layer else { return completion() }
        layer.apply(curve, keyPath: "opacity", to: 0, key: "popoverOpacity", removeOnCompletion: false) { _ in completion() }
    }

    public func remove() {
        for key in Self.keys { view.layer?.removeAnimation(forKey: key) }
        shadow.removeAllAnimations()
        for part in [shade, view] { part.removeFromSuperview() }
        restore()
    }
}
#endif
