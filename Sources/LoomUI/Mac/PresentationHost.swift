import AppKit
import CLoomBridge
import LoomApp; import LoomCore
import LoomNavigation
@_exported import struct LoomNavigation.LoomSwipeTracker

public final class LoomPresentationHost: NSView {
    var blocksMisses = false
    public var followsElementFrame = false
    weak var owner: LoomView?
    weak var page: LoomMacPageView?
    weak var element: Element?

    public override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
    }

    public required init?(coder: NSCoder) { fatalError() }

    public override var isFlipped: Bool { true }
    public override var wantsUpdateLayer: Bool { true }
    public override func updateLayer() {}
    public override func hitTest(_ point: NSPoint) -> NSView? {
        if let page {
            let local = convert(point, from: superview)
            guard !isHidden, bounds.contains(local) else { return nil }
            if let hit = page.presentedHit(self, at: local) { return hit }
            let hit = super.hitTest(point)
            return hit === self ? (blocksMisses ? self : nil) : hit
        }
        return presentedHit(at: convert(point, from: superview)) { $0.resolveNativeHit(super.hitTest(point), point: point, root: self, rootHit: nil)?.appKitView }
    }
    public override func isAccessibilityElement() -> Bool { false }

    func follow(to frame: CGRect, _ curve: LoomCurve) {
        guard let layer else { return self.frame = frame }
        LoomCurve.update(layer, properties: [.position, .bounds], curve: curve) { self.frame = frame }
    }
}

final class LoomHostedPresentation: LoomPresentationRoute {
    weak var originalLayer: CALayer?
    var originalOffset: CGPoint = .zero

    func originalFrame(in root: CALayer) -> CGRect? {
        guard let element, let originalLayer, LoomLayerOrder.reaches(originalLayer, root) else { return nil }
        return originalLayer.convert(LoomPresentationHostPlan.originalFrame(elementFrame: element.frame, offset: originalOffset), to: root)
    }
}

extension LoomFlights {
    static var overlays: [ObjectIdentifier: LoomPresentationHost] = [:]

    static func unclippedHost(frame: CGRect) -> LoomPresentationHost {
        let host = LoomPresentationHost(frame: frame)
        host.layer?.masksToBounds = false
        return host
    }

    static func overlay(in window: LoomHostWindow) -> LoomPresentationHost? {
        guard let content = (window as? NSWindow)?.contentView else { return nil }
        let key = ObjectIdentifier(window)
        if let existing = overlays[key], existing.superview === content {
            if content.subviews.last !== existing { content.addSubview(existing, positioned: .above, relativeTo: nil) }
            return existing
        }
        overlays[key]?.removeFromSuperview()
        let created = unclippedHost(frame: content.bounds)
        created.autoresizingMask = [.width, .height]
        content.addSubview(created, positioned: .above, relativeTo: nil)
        overlays[key] = created
        return created
    }

    static func releaseOverlay(_ window: AnyObject?) {
        guard let window else { return }
        let key = ObjectIdentifier(window)
        guard let overlay = overlays[key] else { return }
        guard LoomPresentationHostPlan.shouldReleaseOverlay(
            usesOverlay: registry.usesOverlay(of: window),
            hasDropAnimation: overlay.layer?.sublayers?.contains(where: { $0.animation(forKey: LoomPresentationHostPlan.dropKey) != nil }) == true
        ) else { return }
        overlay.removeFromSuperview()
        overlays[key] = nil
    }

    static func park(_ launch: LoomFlightLaunch, in window: LoomHostWindow) -> CALayer? {
        guard let snapshot = launch.snapshot, let overlay = overlay(in: window), let layer = overlay.layer else { return nil }
        let parked = CALayer()
        parked.contents = snapshot
        parked.contentsGravity = .resize
        parked.cornerRadius = launch.cornerRadius
        parked.masksToBounds = LoomPresentationHostPlan.shouldMaskParked(cornerRadius: launch.cornerRadius)
        LoomLayerTransaction.still {
            parked.frame = overlay.convert(LoomPresentationHostPlan.parkedFrame(snapshotFrame: launch.snapshotFrame, launchFrame: launch.frame), from: nil)
            layer.addSublayer(parked)
        }
        return parked
    }

    static func fadeParked(_ parked: LoomHostLayer, _ drop: LoomFlightDrop, completion: @escaping () -> Void) {
        guard let parked = parked as? CALayer, parked.superlayer != nil else { return parked.removeFromSuperlayer() }
        LoomLayerTransaction.begin()
        CATransaction.setCompletionBlock { [weak parked] in
            parked?.removeFromSuperlayer()
            completion()
        }
        let group = CAAnimationGroup()
        group.animations = dropAnimations(drop)
        group.duration = drop.span
        group.fillMode = .forwards
        group.isRemovedOnCompletion = false
        parked.add(group, forKey: LoomPresentationHostPlan.dropKey)
        LoomLayerTransaction.commit()
    }

    static func dropAnimations(_ drop: LoomFlightDrop) -> [CAAnimation] {
        drop.tracks.map { track in
            let animation = track.curve.animation(keyPath: track.keyPath, from: CGFloat(1), to: track.to)
            animation.fillMode = .forwards
            animation.isRemovedOnCompletion = false
            return animation
        }
    }
}

enum LoomFlightStandIns {
    static var queue = LoomFlightStandInQueue<CALayer, CALayer>()

    static func show(_ snapshot: LoomPixelImage, crop: CGRect, on image: CALayer, until: CFTimeInterval) {
        image.sublayers?.first { $0.name == ImageLayer.placeholderName }?.removeFromSuperlayer()
        let poster = CALayer()
        poster.name = ImageLayer.placeholderName
        poster.contents = snapshot
        poster.contentsGravity = .resize
        poster.contentsRect = crop
        poster.frame = image.bounds
        image.addSublayer(poster)
        queue.add(poster, over: image, until: until)
        check()
    }

    static func check() {
        let pass = queue.check(at: CACurrentMediaTime(), covers: { $0.superlayer === $1 }, isDrawn: { hasVisiblePixels($0.contents) || $0.sublayers?.contains { $0.name != ImageLayer.placeholderName && hasVisiblePixels($0.contents) } == true })
        for poster in pass.dropped { poster.removeFromSuperlayer() }
        for poster in pass.fading { fade(poster) }
        guard pass.schedulesNext else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + LoomPresentationHostPlan.standInPollInterval) {
            queue.pollFired()
            check()
        }
    }

    static func fade(_ poster: CALayer) {
        LoomLayerTransaction.begin(animated: false)
        CATransaction.setCompletionBlock { [weak poster] in poster?.removeFromSuperlayer() }
        poster.opacity = 0
        let fade = CABasicAnimation("opacity", from: 1, to: 0, seconds: LoomPresentationHostPlan.standInFadeDuration, curve: .init(name: .easeInEaseOut))
        poster.add(fade, forKey: LoomPresentationHostPlan.standInFadeKey)
        LoomLayerTransaction.commit()
    }

    static func hasVisiblePixels(_ contents: Any?) -> Bool {
        guard let contents, CFGetTypeID(contents as CFTypeRef) == CGImage.typeID else { return false }
        let image = contents as! CGImage
        switch image.alphaInfo {
        case .none, .noneSkipFirst, .noneSkipLast:
            return true
        default:
            let size = LoomPictureSample.side
            let format = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
            guard let sample = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: size * 4,
                                         space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: format) else { return false }
            sample.draw(image, in: CGRect(x: 0, y: 0, width: size, height: size))
            return (sample.makeImage()?.dataProvider?.data as Data?).map(LoomPictureSample.isVisible(rgba:)) ?? false
        }
    }
}

extension LoomView {
    public func motionLayers(for element: Element) -> [(CALayer, CGFloat)] {
        let drawn = captureLayers(of: element) ?? LoomLayerOrder.topLayers(element)
        var layers: [(CALayer, CGFloat)] = drawn.compactMap { $0.superlayer == nil ? nil : ($0, 1) }
        for (id, control) in natives {
            guard let owner = renderer.controls[id], owner === element || owner.isDescendant(of: element), let layer = control.view.layer else { continue }
            layers.append((layer, control.view.superview?.isFlipped == true ? 1 : -1))
        }
        return layers
    }

    var presentationRoutes: [ObjectIdentifier: LoomHostedPresentation] {
        get { renderer.presentations }
        set { renderer.presentations = newValue }
    }

    func showPresentationRoutes() {
        LoomLayer.geometryGeneration &+= 1
        updateForReorder(animation: 0, curve: nil)
        rustPage?.showRoutesAgain()
    }

    public func unprojectedFrame(of element: Element) -> CGRect? {
        presentationRoutes[ObjectIdentifier(element)]?.originalFrame(in: renderer.root)
    }
}

public extension LoomLayerSlot {
    convenience init(_ control: LoomNativeControl, flipped: Bool = true) {
        self.init(content: control.view, flipped: flipped, interactive: control.hitPolicy != .none)
    }
}

extension LoomNativeContainerView {
    static func holding(_ control: LoomNativeControl) -> LoomNativeContainerView { LoomLayerSlot(control).slotView }

    func move(to frame: CGRect, curve: LoomCurve?, with control: LoomNativeControl) {
        guard let layer else { return self.frame = frame }
        var targets: [(CALayer, [LoomLayerProperty])] = [(layer, [.position, .bounds, .sublayerTransform])]
        if let inner = control.view.layer { targets.append((inner, [.position, .bounds])) }
        LoomCurve.update(targets, curve: curve) { self.frame = frame }
    }
}

extension LoomModalMorph {
    static func controlShape(_ view: NSView) -> (radius: CGFloat, corners: CACornerMask) {
        let smallestSide = min(view.bounds.width, view.bounds.height) * 0.7
        return LoomModalMorphGeometry.controlShape(
            root: view,
            allCorners: LoomModalMorph.allCorners,
            boundsSize: { $0.bounds.size },
            overrideRadius: { _ in nil },
            providedShape: { ($0 as? LoomMorphCornerProviding).map { ($0.morphCornerRadius, $0.morphCorners) } },
            layerCornerRadius: { node in
                guard let layer = node.layer else { return 0 }
                return LoomModalMorphGeometry.largestCornerRadius(in: layer, smallestSide: smallestSide, cornerRadius: { $0.cornerRadius },
                                                                  boundsSize: { $0.bounds.size }, sublayers: { $0.sublayers ?? [] })
            },
            children: { $0.subviews }
        )
    }

    static func prepare(_ views: [NSView], attach: () -> Void) -> () -> Void {
        let layers = views.compactMap(\.layer).filter { $0.superlayer == nil }
        let opacities = layers.map(\.opacity)
        layers.forEach { $0.opacity = 0 }
        attach()
        if !layers.isEmpty { LoomLayerTransaction.flush() }
        return {
            for (layer, opacity) in zip(layers, opacities) { layer.opacity = opacity }
        }
    }

    static func arrowCursor() { NSCursor.arrow.set() }
    static func systemBeep() { NSSound.beep() }

    static func start(_ request: LoomDocumentModal.MorphRequest) -> LoomDocumentModalMorphing? {
        LoomModalTransition.run(host: request.host, realView: nil, liveContent: request.liveContent, restoreLiveContent: { $0.appKitView.map(request.restore) },
                                controlImage: request.image, backgroundColor: request.background, borderWidth: request.borderWidth, borderColor: request.borderColor,
                                cornerRadius: request.cornerRadius, controlCornerRadius: request.controlCornerRadius, controlCorners: request.controlCorners,
                                control: request.control, modal: request.modal, opening: request.opening, liveControl: request.liveControl.map { (layer: $0.layer, host: $0.host) },
                                startingFrame: request.startingFrame, settings: settings, completion: request.completion)
    }
}

extension LoomHostWindow {
    var isComposing: Bool {
        ((self as? NSWindow)?.firstResponder as? NSTextInputClient)?.hasMarkedText() == true
    }
}

extension LoomModalTransition: LoomDocumentModalMorphing {}

private extension NSView {
    var hostsVisualEffect: Bool { self is NSVisualEffectView || subviews.contains(where: \.hostsVisualEffect) }
}

public typealias LoomPlatformLayer = CALayer
public typealias LoomPlatformCorners = CACornerMask

extension LoomDocumentModal {
    static func hideSource(_ view: NSView) -> () -> Void {
        if view.hostsVisualEffect {
            let hidden = view.isHidden
            view.isHidden = true
            return { [weak view] in view?.isHidden = hidden }
        }
        guard let opacity = view.layer?.opacity else { return {} }
        view.layer?.opacity = 0
        return { [weak view] in view?.layer?.opacity = opacity }
    }

    static let engineMorph = LoomModalMorph.start
}

extension ModalFrame {
    var outline: CGFloat { get { page.layer?.cornerRadius ?? 0 } set { page.clipCorners(to: newValue) } }
    func attachBox() { page.addSubview(box) }
    static func joinRunLoopCommit() { CATransaction.setValue(true, forKey: "modal.chrome") }
}

extension NSWindow {
    func rect(fromScreen rect: CGRect) -> CGRect { convertFromScreen(rect) }
}
