import AppKit
import LoomCore
import LoomCoreAnimation
import LoomGeometry
@_exported import QuartzCore

extension NSResponder: LoomFocusTarget {}
extension NSView: LoomHost {
    public var childHosts: [LoomHost] { subviews }
}
extension NSView: LoomKeyframeTarget {
    public func applyKeyframes(_ k: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, completion: (() -> Void)?) {
        if layer == nil { wantsLayer = true }
        guard let layer else { return }
        LoomKeyframeMirroring.apply(k, to: layer, flippedParent: superview?.isFlipped ?? false, flipped: isFlipped, options, completion: completion)
    }

    public func removeKeyframes() {
        if let layer { LoomKeyframeMirroring.remove(from: layer) }
    }
}
extension NSView: LoomFocusHost {}
extension NSWindow: LoomHostWindow {
    public var focusTarget: LoomFocusTarget? { firstResponder }
}
extension NSView: LoomFollowingView {}
package extension LoomHostWindow {
    var focusedHost: LoomFocusHost? {
        if let editor = focusTarget as? NSTextView, editor.isFieldEditor { return editor.delegate as? NSView }
        return focusTarget as? NSView
    }

    func focus(_ target: LoomFocusTarget) -> Bool { (self as? NSWindow)?.makeFirstResponder(target as? NSResponder) ?? false }
}
extension CALayer: LoomHostLayer {}
extension CATransaction: LoomTransactionHost {}
public typealias LoomLayerTransaction = LoomLayerTransactions<CATransaction>

package final class LoomNativeContainerView: NSView {
    let content: NSView?
    var resized: ((CGSize) -> Void)?
    var moved: ((Bool) -> Void)?
    var pointerMoved: ((NSEvent) -> Void)?
    var pointerExited: ((NSEvent) -> Void)?
    var route: ((NSView, CGPoint) -> NSView?)?

    package override func mouseMoved(with event: NSEvent) {
        if let pointerMoved { pointerMoved(event) } else { super.mouseMoved(with: event) }
    }

    package override func mouseEntered(with event: NSEvent) {
        if let pointerMoved { pointerMoved(event) } else { super.mouseEntered(with: event) }
    }

    package override func mouseExited(with event: NSEvent) {
        if let pointerExited { pointerExited(event) } else { super.mouseExited(with: event) }
    }

    package override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        moved?(true)
    }
    package override func setFrameOrigin(_ point: NSPoint) {
        let changed = point != frame.origin
        super.setFrameOrigin(point)
        if changed { moved?(false) }
    }
    var passThroughBackground = false
    var ignoreHits = false
    let takesHits: Bool
    var usesFlippedCoordinates = true
    var accepts: ((CGPoint) -> Bool)?
    var press: ((NSEvent) -> Void)?
    var zoom: ((NSEvent) -> Bool)?
    package override func mouseDown(with event: NSEvent) {
        if let press { press(event) } else { super.mouseDown(with: event) }
    }
    package override func magnify(with event: NSEvent) {
        if zoom?(event) != true { super.magnify(with: event) }
    }
    private var mirror = LoomSlotMirror.none

    init(_ content: NSView?, takesHits: Bool) {
        self.content = content
        self.takesHits = takesHits
        super.init(frame: content?.frame ?? .zero)
        wantsLayer = true
        layer?.masksToBounds = true
        if let content {
            content.frame = bounds
            addSubview(content)
        }
    }

    package required init?(coder: NSCoder) { fatalError() }

    package override var isFlipped: Bool { usesFlippedCoordinates }
    package override var wantsUpdateLayer: Bool { true }
    package override func hitTest(_ point: NSPoint) -> NSView? {
        LoomSlotHit<NSView>(ignored: ignoreHits, takesHits: takesHits, passesBackground: passThroughBackground, accepts: accepts, route: route)
            .target(in: self, at: point) { super.hitTest($0) }
    }

    package override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        resized?(newSize)
        if let content, content.frame != bounds { content.frame = bounds }
        applyMirror()
    }

    package override func updateLayer() {
        super.updateLayer()
        applyMirror()
    }

    package func setMirror(_ value: CGPoint) {
        let value = LoomSlotMirror(x: value.x, y: value.y)
        guard value != mirror else { return }
        mirror = value
        applyMirror()
    }

    private func applyMirror() {
        guard let layer else { return }
        let transform = CATransform3D(mirror.transform(size: bounds.size, anchor: layer.anchorPoint))
        guard !CATransform3DEqualToTransform(layer.sublayerTransform, transform) else { return }
        LoomLayerTransaction.begin(animated: false)
        layer.sublayerTransform = transform
        LoomLayerTransaction.commit()
    }
}

open class LoomStageView: NSView {
    public override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.masksToBounds = true
        autoresizesSubviews = false
    }

    public required init?(coder: NSCoder) { nil }

    public override var isFlipped: Bool { true }
    public override var wantsDefaultClipping: Bool { false }
}

open class LoomLayerSlot {
    package let slotView: LoomNativeContainerView
    public var view: NSView { slotView }
    package var passThroughBackground: Bool {
        get { slotView.passThroughBackground }
        set { slotView.passThroughBackground = newValue }
    }
    package var ignoreHits: Bool {
        get { slotView.ignoreHits }
        set { slotView.ignoreHits = newValue }
    }

    public func interaction(accepts: @escaping (CGPoint) -> Bool, press: @escaping (NSEvent) -> Void, zoom: @escaping (NSEvent) -> Bool) {
        slotView.accepts = accepts
        slotView.press = press
        slotView.zoom = zoom
    }

    public var onResize: ((CGSize) -> Void)? {
        get { slotView.resized }
        set { slotView.resized = newValue }
    }
    public var onMove: ((Bool) -> Void)? {
        get { slotView.moved }
        set { slotView.moved = newValue }
    }

    public init(content: NSView? = nil, flipped: Bool = true, interactive: Bool = false) {
        slotView = LoomNativeContainerView(content, takesHits: interactive)
        slotView.usesFlippedCoordinates = flipped
    }
}

private final class LoomSlotMask: CAGradientLayer {}

public enum LoomSlotSurface {
    public static func apply(_ style: ElementStyle, to view: LoomHost) {
        guard let view = view.appKitView, let layer = view.layer else { return }
        let plan = LoomSlotSurfacePlan(style)
        let selected = plan.corners.map { CACornerMask(rawValue: $0.mask) } ?? LoomCornerRadii.all
        if layer.maskedCorners != selected { layer.maskedCorners = selected }
        if layer.cornerRadius != plan.cornerRadius { layer.cornerRadius = plan.cornerRadius }
        if layer.masksToBounds != plan.masksToBounds { layer.masksToBounds = plan.masksToBounds }
        layer.loomContinuousCorners = plan.continuousCorners
        guard let content = view.subviews.first?.layer else { return }
        guard let fade = plan.fade else {
            if content.mask is LoomSlotMask { content.mask = nil }
            return
        }
        LoomLayerTransaction.still { apply(fade, to: content) }
    }

    private static func apply(_ fade: LoomSlotFade, to content: CALayer) {
        let gradient: LoomSlotMask
        if let current = content.mask as? LoomSlotMask {
            gradient = current
        } else {
            gradient = LoomSlotMask()
            gradient.colors = LoomSlotFade.strengths.map { CGColor(gray: 0, alpha: CGFloat($0)) }
            content.mask = gradient
        }
        let frame = CGRect(origin: .zero, size: content.bounds.size)
        if gradient.frame != frame { gradient.frame = frame }
        let locations = fade.locations.map { NSNumber(value: $0) }
        switch fade.step(from: gradient.locations?.map(\.doubleValue), shown: gradient.presentation()?.locations?.map(\.doubleValue)) {
        case .stay: return
        case .place: break
        case let .move(from, curve): gradient.add(curve.animation(keyPath: "locations", from: from.map { NSNumber(value: $0) }, to: locations), forKey: "locations")
        }
        gradient.locations = locations
    }
}

public enum LoomMainScreen {
    public static var scale: CGFloat? { NSScreen.main?.backingScaleFactor }
}

public enum LoomMotionPreferences {
    public static var reduceMotion: Bool {
        NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    }
}

public extension LoomHost {
    var appKitView: NSView? { self as? NSView }

    func move(to frame: CGRect, duration: TimeInterval, timing: CAMediaTimingFunction, completion: (() -> Void)? = nil) {
        guard duration > 0, let view = appKitView else {
            self.frame = frame
            completion?()
            return
        }
        NSAnimationContext.runAnimationGroup({ context in
            context.duration = duration
            context.timingFunction = timing
            view.animator().frame = frame
        }, completionHandler: completion)
    }

    func postLayoutChange(focusing element: Any? = nil) {
        guard let element else { return NSAccessibility.post(element: self, notification: .layoutChanged) }
        NSAccessibility.post(element: self, notification: .layoutChanged, userInfo: [.uiElements: [element]])
    }

    var displayScopeAnchor: AnyObject? {
        guard let view = appKitView, let window = view.window else { return nil }
        var anchor: AnyObject = window
        var current: NSView? = view
        while let candidate = current {
            if candidate is NSScrollView {
                anchor = candidate
            }
            current = candidate.superview
        }
        return anchor
    }
}

package enum LoomLayerHost {
    package static func make(frame: CGRect) -> (view: LoomHost, layer: CALayer)? {
        let view = NSView(frame: frame)
        view.wantsLayer = true
        return view.layer.map { (view, $0) }
    }
}

package extension LoomHost {
    var parentHost: LoomHost? { appKitView?.superview }
    var visibleBounds: CGRect { appKitView?.visibleRect ?? .null }

    func addHost(_ host: LoomHost) {
        if let view = host.appKitView { appKitView?.addSubview(view) }
    }

    func layoutNow() { appKitView?.layoutSubtreeIfNeeded() }

    func pinSize() -> () -> Void {
        guard let view = appKitView else { return {} }
        let mask = view.autoresizingMask
        view.autoresizingMask = []
        return { view.autoresizingMask = mask }
    }

    func rect(_ rect: CGRect, from host: LoomHost) -> CGRect { appKitView?.convert(rect, from: host.appKitView) ?? rect }
    func point(_ point: CGPoint, from host: LoomHost) -> CGPoint { appKitView?.convert(point, from: host.appKitView) ?? point }
}

public extension LoomInputEvent {
    var appKitEvent: NSEvent? { self as? NSEvent }
}

package extension NSView {
    func embeddedInHost(drawsOutsideFrame: Bool) -> LoomHost {
        let host = NSView()
        frame = host.bounds
        autoresizingMask = [.width, .height]
        host.addSubview(self)
        if drawsOutsideFrame {
            host.clipsToBounds = false
            clipsToBounds = false
        }
        return host
    }
}

public extension LoomHostLayer {
    var appKitLayer: CALayer? { self as? CALayer }
    var owningHost: LoomHost? {
        var current = appKitLayer
        while let layer = current {
            if let view = layer.delegate as? NSView { return view }
            current = layer.superlayer
        }
        return nil
    }
}

public extension Element {
    var appKitLayer: CALayer? { renderObject as? CALayer }
}

public extension NSWindow {
    @_disfavoredOverload @discardableResult
    func makeFirstResponder(_ target: LoomFocusTarget?) -> Bool { makeFirstResponder(target as? NSResponder) }
}

public enum LoomApplicationFocus {
    public static let gained = [NSApplication.didBecomeActiveNotification, NSWindow.didBecomeKeyNotification]
    public static let lost = [NSApplication.didResignActiveNotification, NSWindow.didResignKeyNotification]
    public static var isActive: Bool { NSApp?.isActive == true }
}

extension CGContext {
    package func configureGlyphs(smooth: Bool) {
        setAllowsAntialiasing(true)
        setShouldAntialias(true)
        setAllowsFontSubpixelPositioning(true)
        setShouldSubpixelPositionFonts(true)
        setAllowsFontSmoothing(smooth)
        setShouldSmoothFonts(smooth)
    }
}

package final class LoomSingleLineEditor {
    package init() {}

    package var onBecome: (() -> Void)?
    package var onResign: (() -> Void)?
    private var attachment: NSKeyValueObservation?
    private var focus: NSKeyValueObservation?
    private var active = false

    package func bind(_ input: NSTextView) {
        attachment = input.observe(\.window, options: [.initial]) { [weak self] editor, _ in
            guard let self else { return }
            focus = editor.window?.observe(\.firstResponder, options: [.initial]) { [weak self, weak editor] window, _ in
                self?.setActive(window.firstResponder === editor)
            }
            if editor.window == nil { setActive(false) }
        }
    }

    private func setActive(_ value: Bool) {
        guard value != active else { return }
        active = value
        if value { onBecome?() } else { onResign?() }
    }

    package static func normalize(_ input: NSTextView) {
        guard !input.hasMarkedText(), let line = LoomSingleLineText(input.string, selection: input.selectedRange()) else { return }
        input.string = line.text
        input.setSelectedRange(line.selection)
    }

    package static func make() -> NSTextView {
        let input: NSTextView
        if #available(macOS 13.0, *) {
            input = NSTextView(usingTextLayoutManager: false)
        } else {
            input = NSTextView(frame: .zero)
        }
        input.focusRingType = .none
        input.backgroundColor = .clear
        input.drawsBackground = false
        input.isRichText = false
        input.allowsUndo = false
        input.isAutomaticTextCompletionEnabled = false
        input.isContinuousSpellCheckingEnabled = false
        input.isGrammarCheckingEnabled = false
        input.isAutomaticSpellingCorrectionEnabled = false
        input.isAutomaticTextReplacementEnabled = false
        input.isAutomaticQuoteSubstitutionEnabled = false
        input.isAutomaticDashSubstitutionEnabled = false
        if #available(macOS 14.0, *) {
            input.inlinePredictionType = .no
        }
        if #available(macOS 15.0, *) {
            input.writingToolsBehavior = .none
        }
        input.textContainer?.maximumNumberOfLines = 1
        input.textContainer?.widthTracksTextView = true
        input.textContainer?.heightTracksTextView = false
        input.isHorizontallyResizable = false
        input.isVerticallyResizable = false
        return input
    }
}
