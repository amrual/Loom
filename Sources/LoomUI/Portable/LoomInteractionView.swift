import Foundation
import LoomApp; import LoomCore
#if LOOM_PORTABLE
import LoomNavigation
#else
import AppKit
#endif

public final class LoomInteractionView: LoomPlatformView, LoomInteractionProxy {
    weak var host: (any LoomPageView)?
    let elementId: String
    var capturesSnapshot = true
    private var hold = LoomInteractionHold()

    init(host: any LoomPageView, elementId: String) {
        (self.host, self.elementId) = (host, elementId)
        super.init(frame: .zero)
        #if LOOM_PORTABLE
        isEventLess = true
        #else
        wantsLayer = true
        #endif
    }

    #if LOOM_PORTABLE
    required public init(frame: CGRect) { elementId = ""; super.init(frame: frame) }
    public override var alphaValue: CGFloat { didSet { if alphaValue != oldValue { syncHold() } } }
    #else
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    public override var isFlipped: Bool { true }
    public override func hitTest(_ point: NSPoint) -> NSView? { nil }
    public override func accessibilityIsIgnored() -> Bool { true }
    public override func makeBackingLayer() -> CALayer {
        let layer = LoomInteractionLayer()
        layer.onOpacity = { [weak self] in self?.syncHold() }
        return layer
    }
    public override func copy() -> Any {
        let view = NSView(frame: bounds)
        view.wantsLayer = true
        if let layer = view.layer { (layer.contents, layer.contentsGravity, layer.masksToBounds) = (elementSnapshot, .resize, true) }
        view.layer?.cornerRadius = layer?.cornerRadius ?? 0
        return view
    }
    #endif

    public override var isHidden: Bool { didSet { if isHidden != oldValue { syncHold() } } }
    public var elementSnapshot: LoomPixelImage? { capturesSnapshot ? host?.snapshot(id: elementId, scale: nil) : nil }
    var isHeld: Bool { hold.isHeld }

    private func syncHold() {
        #if LOOM_PORTABLE
        let opacity: Float? = Float(alphaValue)
        #else
        let opacity = layer?.opacity
        #endif
        guard let held = hold.change(isHidden: isHidden, opacity: opacity, isAttached: host != nil) else { return }
        #if LOOM_PORTABLE
        (host as? LoomView)?.holdInteraction(held, id: elementId)
        #else
        (host as? LoomMacPageView)?.conceal(held, id: elementId)
        #endif
    }

    func place(_ frame: CGRect, cornerRadius: CGFloat) {
        if self.frame != frame { self.frame = frame }
        #if LOOM_PORTABLE
        if self.cornerRadius != cornerRadius { self.cornerRadius = cornerRadius }
        #else
        if layer?.cornerRadius != cornerRadius { layer?.cornerRadius = cornerRadius }
        #endif
    }

    func detach() {
        #if LOOM_PORTABLE
        if superview === host { removeFromSuperview() }
        host = nil
        #else
        host = nil
        removeFromSuperview()
        #endif
    }
}
