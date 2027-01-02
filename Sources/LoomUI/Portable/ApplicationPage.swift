import Foundation
import LoomApp
import LoomBridge
import LoomCore

private final class PageImages: LoomImageSource {
    weak var page: Page?
    let version: (String) -> UInt64?
    init(_ page: Page, _ version: @escaping (String) -> UInt64?) { self.page = page; self.version = version }

    func handles(_ name: String) -> Bool { version(name) != nil }
    func contentIdentity(_ name: String) -> String { "\(name):\(version(name) ?? 0)" }
    func imageSize(_ name: String, scale: CGFloat) -> CGSize? { nil }
    func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
        loadImage(name, size: size, scale: scale, options: LoomImageOptions(), update: update)
    }
    func loadImage(_ name: String, size: CGSize, scale: CGFloat, options: LoomImageOptions, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
        guard let page, let version = version(name),
              let pixels = LoomRuntimeLimits.bitmap(width: size.width, height: size.height, scale: scale) else { return nil }
        let spec = MediaRequest(width: pixels.width, height: pixels.height, size: size, scale: scale, version: version, options: options)
        return LoomImageRequest(cancel: page.media(name, request: spec) { media, picture, animated in
            guard let media else { update(picture, animated); return true }
            #if os(macOS) && !LOOM_PORTABLE
            guard let image = LoomBitmap.image(media.pixels, width: media.width, height: media.height, bytesPerRow: media.stride,
                                               space: LoomRasterSpace.sRGB, bits: 8, format: LoomBitmap.bgra) else { return false }
            #else
            guard let image = LoomPixelGrid(width: media.width, height: media.height, bytesPerRow: media.stride, pixels: Array(media.pixels)).image else { return false }
            #endif
            update(image, false)
            return true
        })
    }
}

extension LoomUIContext {
    func isWidgetHost(trust: LoomTrust) -> Bool {
        trust == .untrusted && sandboxHost == nil && pageRules == "widget" && maximumElements <= 2048 &&
        usesFrameTimers && !virtualizesLists && theme.symbolsOnly && theme.images == nil &&
        nativeControls.isEmpty && makeNativeControl == nil && measureNativeControl == nil
    }

    func permitsSandbox(_ id: DocumentID, document: Document, trust: LoomTrust, assets: Bool = false) -> Bool {
        if id == "widget" { return !assets && isWidgetHost(trust: trust) }
        guard trust == .user, let sandboxHost, id == sandboxHost.rawValue,
              maximumElements <= LoomRuntimeLimits.elements, !usesFrameTimers, virtualizesLists,
              nativeControls.isEmpty, makeNativeControl == nil, measureNativeControl == nil else { return false }
        switch sandboxHost {
        case .skinDrawer: return maximumElements <= 2048 && pageRules == nil && !document.uses(.physics, .game, .scene3d)
        case .miniApp: return !assets && pageRules == nil && theme.images == nil
        case .sceneOverlay: return pageRules == "overlay" && document.uses(.scene3d) && !document.uses(.physics, .game)
        case .game: return pageRules == nil && document.uses(.physics, .game, .scene3d)
        case .studioPreview, .studioOverlay, .addon, .addonOverlay:
            let overlay = sandboxHost == .studioOverlay || sandboxHost == .addonOverlay
            return pageRules == (overlay ? "overlay" : nil) && !document.uses(.physics, .game, .scene3d)
        }
    }

    func applying(_ environment: LoomApp.Environment) -> Self {
        var next = self
        if !environment.language.isEmpty { next.locale = Locale(identifier: environment.language) }
        if !environment.palette.isEmpty { next.theme.colors.merge(environment.palette.mapValues(LoomTheme.rgba)) { $1 } }
        if environment.typeScale != 1 {
            next.theme.fontSizes = theme.fontSizes.mapValues { ($0.0 * CGFloat(environment.typeScale), $0.1) }
            next.theme.nativeFonts = [:]
        }
        return next
    }

    fileprivate mutating func bind(_ page: Page, document: Document, trust: LoomTrust) throws {
        guard libraries.violation(document, trust: trust) == nil else { throw PageFailure(.refused, .open) }
        let missing = document.functions.filter { libraries.isUnimplemented($0) }
        if missing.isEmpty { return }
        libraries = libraries.merged(with: LoomLibraries([]))
        for name in missing {
            if let f = libraries.function(name, kind: .async), !libraries.isImplemented(f) {
                libraries.implementAsync(name) { [weak page] args, call in
                    guard let page else { return }
                    call.onCancel(page.call(name, args, .async) { result in
                        switch result {
                        case let .success(value): call.reply(value)
                        case let .failure(error): call.fail(error.value ?? .string(error.reason.rawValue))
                        }
                    })
                }
            }
            if let f = libraries.function(name, kind: .source), !libraries.isImplemented(f) {
                libraries.implementSource(name) { [weak page] args, _, publish in
                    page?.call(name, args, .source) { [weak page] result in
                        switch result {
                        case let .success(value): publish(value)
                        case let .failure(error): page?.sourceFailed(error)
                        }
                    } ?? {}
                }
            }
            if let f = libraries.function(name, kind: .action), !libraries.isImplemented(f) {
                libraries.implementAction(name) { [weak page] args, _ in page?.call(name, args, .action) }
            }
        }
    }
}

#if LOOM_PORTABLE
public extension LoomView {
    func followPageScroll(_ report: @escaping (any LoomScrollMetrics) -> Void) { onScroll = report }

    func interactiveRegion(at point: CGPoint) -> (id: String, frame: CGRect)? {
        guard let element = interactiveElement(at: point), !element.style.id.isEmpty else { return nil }
        return (element.style.id, rect(of: element))
    }

}
#endif

public extension LoomPlatformView {
    static func openPage(id: String = "embedded", document: Document, context: LoomUIContext = .init(theme: .light, localize: { $0 }), initialState: [String: Value] = [:], frame: CGRect = .zero,
                         images: LoomImageSource? = nil, media: LoomNativeControlFactory? = nil, mediaMeasure: LoomNativeControlMeasure? = nil,
                         layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .app, hostTextRegistry: LoomHostText? = nil,
                         startsSources: Bool = true, rendersInitially: Bool = true) -> any LoomPageView {
        #if LOOM_PORTABLE
        let view = LoomView(document: document, context: context, initialState: initialState, frame: frame, images: images, media: media, layers: layers, trust: trust, startsSources: startsSources, rendersInitially: rendersInitially, hostTextRegistry: hostTextRegistry)
        if let mediaMeasure { view.mediaMeasure = mediaMeasure }
        #else
        precondition(trust == .app)
        let view = LoomMacPageView.chrome(document, id: id, context: context, state: initialState, frame: frame, images: images,
                                          media: media, mediaMeasure: mediaMeasure, layers: layers, texts: hostTextRegistry, startsSources: false)
        view.apply(LoomApplicationPage.currentEnvironment, context: nil)
        if startsSources { view.session.activateSources() }
        if rendersInitially { view.updateNow() }
        #endif
        return view
    }

    static func destination<Host: LoomPlatformView>(id: DocumentID, document: Document, context: LoomUIContext, frame: CGRect, trust: LoomTrust,
                            over window: LoomPlatformWindow? = nil, covering parent: LoomPlatformView? = nil,
                            mediaVersion: ((String) -> UInt64?)? = nil, mount: @escaping (Host) -> Void) -> Destination {
        let target = window ?? parent?.window
        let needsWindow = target != nil, needsParent = parent != nil
        return Destination { [weak target, weak parent] page, requested, values, environment in
            guard !needsWindow || target?.contentView != nil, !needsParent || parent != nil,
                  parent == nil || parent?.window === target else { throw PageFailure(.unavailable, .open) }
            let isSheet = target != nil && document.slot(named: "modal") != nil
            func place(_ host: Host) {
                if !isSheet, let container = parent ?? target?.contentView, let session = page.session {
                    session.onPageRetired = { [weak host, retired = session.onPageRetired] in
                        host?.removeFromSuperview()
                        retired?()
                    }
                    container.addSubview(host)
                }
                mount(host)
            }
            guard requested == id else { throw PageFailure(.missing, .open) }
            guard values.keys.allSatisfy({ document.slot(named: $0) != nil }) else { throw PageFailure(.missing, .open) }
            var base = context
            try base.bind(page, document: document, trust: trust)
            #if LOOM_PORTABLE
            let view = LoomView(document: document, context: base.applying(environment), initialState: values, frame: frame,
                                images: mediaVersion.map { PageImages(page, $0) }, trust: trust, startsSources: false, rendersInitially: false)
            guard let host = view as? Host else { throw PageFailure(.unavailable, .open) }
            try page.attach(view.runtime) { next in view.apply(next, context: base.applying(next)) }
            view.onEmit = { [weak page] in page?.emit($0, $1) }
            view.apply(environment, context: nil)
            #else
            guard trust == .app || (base.permitsSandbox(id, document: document, trust: trust) && mediaVersion == nil) else { throw PageFailure(.refused, .open) }
            let view = LoomMacPageView(page: page, document: document, context: base.applying(environment), values: values, frame: frame,
                                       images: mediaVersion.map { PageImages(page, $0) }, trust: trust)
            guard let host = view as? Host else { throw PageFailure(.unavailable, .open) }
            try page.attach(view.session) { next in view.apply(next, context: base.applying(next)) }
            #endif
            let sheet = isSheet ? target.map { ModalSheet(page, view, over: $0, covering: parent) } : nil
            place(host)
            guard !page.closed else { return }
            #if LOOM_PORTABLE
            view.startSources()
            view.updateNow()
            #else
            if view.playbackActive { view.session.activateSources() }
            if !page.closed { view.apply(environment, context: nil) }
            #endif
            sheet?.show()
        }
    }

}

#if LOOM_PORTABLE
extension LoomView {
    fileprivate func apply(_ environment: LoomApp.Environment, context: LoomUIContext?) {
        performPresentationUpdate {
            userInterfaceLayoutDirection = environment.direction == .rightToLeft ? .rightToLeft : .leftToRight
            if let context { update(context: context) }
            runtime.set(LoomDisplaySettings.motionSlot, .bool(environment.reducedMotion))
        }
    }
}
#endif

extension Document {
    var isBlank: Bool { nodes.allSatisfy { $0.kind == .spacer } }
}

public protocol LoomPageView: LoomDocumentHost, LoomSplitPane, LoomHostFramedControl, LoomThemeReader, LoomFrameDriver, LoomFramePlayback where Self: LoomPageHostView {
    func setPlaybackActive(_ active: Bool)
    #if LOOM_PORTABLE
    var lazyViewportPadding: CGFloat { get set }
    var lazyKeep: CGFloat { get set }
    var surface: LoomViewSurface { get }
    var accessibility: LoomHostAccessibility { get set }
    var copyAttributedText: LoomAttributedTextCopier? { get set }
    func hostTooltips(_ rects: [CGRect], _ text: @escaping () -> String) -> AnyObject
    #endif
    var images: LoomImageSource? { get set }
    var media: LoomNativeControlFactory? { get set }
    var mediaMeasure: LoomNativeControlMeasure? { get set }
    var hostedLayers: LoomHostedLayerFactory? { get set }
    var childDocuments: [String: LoomChildDocument] { get set }
    var acceptsFocus: Bool { get set }
    var usesAppKitAccessibility: Bool { get set }
    var hostAccessibilityHitTest: ((CGPoint, () -> Any?) -> Any?)? { get set }
    var hostAccessibilityChildren: ((() -> [Any]?) -> [Any]?)? { get set }
    var textFieldInset: CGFloat { get set }
    var structuralAnimation: Double { get set }
    var sounds: LoomAudioAssetSource? { get set }
    var models: LoomModelAssetSource? { get set }
    var hapticBudget: LoomHapticBudget { get set }
    var metrics: LoomMetrics { get }
    var onUpdate: ((LoomMetrics) -> Void)? { get set }
    func hasControl(at point: CGPoint) -> Bool
    func hideFromAccessibility()
    func snapshotImage(scale: CGFloat) -> LoomPixelImage?
    var onWindowChange: ((LoomWindowChange) -> Void)? { get set }
    var firstMouse: ((LoomPlatformEvent?) -> Bool)? { get set }
    var onFrameSizeChange: ((CGSize, CGSize) -> Void)? { get set }
    var onLiveResize: ((LoomLiveResizeEvent) -> Void)? { get set }
    var isLiveResizing: Bool { get }
    var renderPasses: Int { get }
    var isUpdating: Bool { get }
    func performPresentationUpdate(_ changes: () -> Void)
    var hostedAccessibilityList: LoomHostedAccessibilityList? { get set }
    var onHostHide: (() -> Void)? { get set }
    var onHostUnhide: (() -> Void)? { get set }
    var onHostAppearanceChange: (() -> Void)? { get set }
    var onVisibleRectChange: ((CGRect) -> Void)? { get set }
    var shouldScroll: ((LoomPlatformEvent) -> Bool)? { get set }
    var makeRevealIcon: LoomRevealIconFactory? { get set }
    var allowsRevealDirection: ((CGFloat) -> Bool)? { get set }
    var onRevealChange: ((String?) -> Void)? { get set }
    var isRevealActive: Bool { get }
    var isRevealOpen: Bool { get }
    var isTrackingReveal: Bool { get }
    func closeReveal(animated: Bool)
    var allowsHitTest: ((CGPoint) -> Bool)? { get set }
    var hitTestRegions: [CGRect]? { get set }
    var claimsHitBeforeSubviews: ((CGPoint) -> Bool)? { get set }
    var claimsUnhandledHit: ((CGPoint) -> Bool)? { get set }
    var passesThroughNonInteractive: Bool { get set }
    var passesThroughUnpainted: Bool { get set }
    var theme: LoomTheme { get }
    func replaceTheme(_ next: LoomTheme)
    var backgroundToken: String { get set }
    var aboveNativesInScrolls: Bool { get set }
    var liftsContentOverMedia: Bool { get set }
    var pagerBlocksSwipeBack: Bool { get }
    var tracksPointerInActiveApp: Bool { get set }
    var preservesPointerFocus: ((CGPoint) -> Bool)? { get set }
    var renderMargins: (create: CGFloat, keep: CGFloat) { get set }
    var rigidListRows: Bool { get set }
    var listMoveBackdrop: String? { get set }
    func pulseFocus(id: String, since: TimeInterval)
    var tracksPointerDuringDrag: Bool { get set }
    var pointerTrackingRects: [CGRect]? { get set }
    var pausesWhenInactive: Bool { get set }
    var menuEvent: LoomPlatformEvent? { get }
    var activationEvent: LoomPlatformEvent? { get }
    var activeElementRect: CGRect? { get }
    var onEmit: ((String, [Value]) -> Void)? { get set }
    func update(theme context: LoomUIContext)
    func update(context: LoomUIContext, document: Document?)
    func reload(context: LoomUIContext, document: Document)
    func childView(id: String) -> (any LoomPageView)?
    var onHostPointerMove: ((CGPoint?) -> Void)? { get set }
    var pointerCursor: ((CGPoint) -> LoomPlatformCursor?)? { get set }
    var onHostPrimaryPointer: ((LoomPlatformEvent, CGPoint) -> Bool)? { get set }
    var onHostSecondaryPointer: ((LoomPlatformEvent, CGPoint) -> Bool)? { get set }
    var hostHitTest: ((CGPoint, () -> LoomPlatformView?) -> LoomPlatformView?)? { get set }
    var horizontalScrollClaim: ((CGPoint) -> Bool)? { get set }
    var dragThreshold: CGFloat { get set }
    var onHostLayout: (() -> Void)? { get set }
    var onHostScrollWheel: ((LoomPlatformEvent) -> Bool)? { get set }
    var onUnconsumedScrollWheel: ((LoomPlatformEvent) -> Bool)? { get set }
    var onHostMagnify: ((LoomPlatformEvent) -> Bool)? { get set }
    var onWindowWillChange: ((LoomPlatformWindow?) -> Void)? { get set }
    var documentTextInput: LoomDocumentTextInput? { get set }
    var onKeyboardFocus: ((Bool) -> Void)? { get set }
    var companions: [ObjectIdentifier: AnyObject] { get set }
    func setContextualPaint(_ paint: LoomContextPaint?)
    func setContextualPaint(_ paint: LoomContextPaint?, invalidating rect: CGRect)
    func measurePage(in size: CGSize) -> CGSize
    func revealWhenReady(id: String, flash: Bool)
    var windowAttachment: UInt64 { get }
    var windowOverlays: [LoomWindowOverlay] { get set }
    var overlayEffects: LoomOverlayEffectFactory? { get set }
    var hasTextInput: Bool { get }
    func firstTextInputResponder() -> LoomPlatformResponder?
    var hasPendingUpdate: Bool { get }
    func pagerWheel(_ event: LoomInputEvent) -> Bool
    func invalidateMedia(_ matching: (String) -> Bool)
    func nativeView(id: String) -> LoomPlatformView?
    func releaseNative(id: String) -> LoomPlatformView?
    func setGradientSpace(_ name: String, offset: CGFloat, color: @escaping (CGFloat) -> LoomColor)
    func removeGradientSpace(_ name: String)
    func interactiveRegion(at point: CGPoint) -> (id: String, frame: CGRect)?
    func interactionView(id: String) -> LoomPlatformView?
    func setInteractionHidden(_ hidden: Bool, id: String)
    func refreshInlinePlayback()
    func attachmentLayer(id: String) -> LoomPlatformLayer?
    func attachmentLayers(id: String) -> [LoomPlatformLayer]
    func snapshot(id: String, scale: CGFloat?) -> LoomPixelImage?
    func snapshotPicture(in region: CGRect) -> LoomPixelImage?
    func artworkImage(source: String, scale: CGFloat) -> LoomPixelImage?
    func setScrollInsets(top: CGFloat, bottom: CGFloat)
    var scrollElasticity: LoomScrollElasticity { get set }
    func followPageScroll(_ report: @escaping (any LoomScrollMetrics) -> Void)
    var selectedPageText: (id: String, range: NSRange, text: String)? { get }
    func clearTextSelection(inID id: String)
    var hostedTextSelection: LoomHostedTextSelection? { get set }
    var focusedFieldId: String? { get }
    var hasEnteredText: Bool { get }
    @discardableResult func paste(_ text: String) -> Bool
    func shake(id: String, silent: Bool)
    func shakeWhole(id: String)
    func revealMinimalWhenReady(id: String, edge: String, previous: String?)
    func textInputResponder(id: String) -> LoomPlatformResponder?
    @discardableResult func focusField(id: String, selectAll: Bool) -> Bool
    @discardableResult func reveal(id: String, animated: Bool, flash: Bool) -> Bool
    var inputCaptureHint: String? { get set }
    var pointerLocked: Bool { get }
    var inputCaptureHintShown: Bool { get }
    func showInputCaptureHint()
    func hideInputCaptureHint()
    func releasePointerLock()
    func routeCapturedPointer(_ event: LoomInputEvent) -> Bool
    func capturesGesture(_ event: LoomInputEvent) -> Bool
    func deliverCapturedGesture(_ event: LoomInputEvent)
    func routeGameKey(_ event: LoomInputEvent, down: Bool)
    var routesKeys: Bool { get set }
    var routesShortcutKeys: Bool { get set }
    var effectBudget: LoomEffectBudget? { get set }
}

public extension LoomPageView {
    func update(context: LoomUIContext) { update(context: context, document: nil) }
}

extension LoomPageView {
    #if LOOM_PORTABLE
    var presentedPage: LoomBridgeObject? { (self as? LoomView)?.presentedPage ?? rowSession?.handle }
    var firstScrollIdentity: UInt64? { (self as? LoomView)?.firstScroll()?.scrollInstance ?? LoomPageScroll(presentedPage)?.identity }
    func menuPoint(fromScreen point: CGPoint) -> CGPoint { let local = self.point(fromScreen: point); return (self as? LoomView)?.projectedPoint(fromView: local) ?? local }
    #else
    var presentedPage: LoomBridgeObject? { rowSession?.handle }
    var firstScrollIdentity: UInt64? { LoomPageScroll(presentedPage)?.identity }
    func menuPoint(fromScreen point: CGPoint) -> CGPoint { self.point(fromScreen: point) }
    #endif
}


public final class LoomApplicationPage: PageEvents {
    public private(set) var platformView: (any LoomPageView)!
    #if LOOM_PORTABLE
    public var view: LoomView! { platformView as? LoomView }
    #endif
    public private(set) var page: Page?
    private weak var requests: PageEvents?
    private var base: LoomUIContext
    public var onReady: (() -> Void)?
    public var onEvent: ((String, [LoomApp.Value]) -> Void)?
    public var onFailure: ((PageFailure) -> Void)?
    private let id: String
    private var hasStarted = false, wasReady = false

    public init(id: String?, document: Document, context: LoomUIContext, initialState: [String: LoomApp.Value], frame: CGRect,
                images: LoomImageSource? = nil, models: LoomModelAssetSource? = nil, media: LoomNativeControlFactory? = nil, mediaMeasure: LoomNativeControlMeasure? = nil,
                layers: LoomHostedLayerFactory? = nil, trust: LoomTrust, hostTextRegistry: LoomHostText? = nil, events: PageEvents? = nil, mountsPlatformView: Bool = true, usesContextInk: Bool = false) {
        (self.id, requests, base) = (id ?? "embedded", events, context)
        #if os(macOS) && !LOOM_PORTABLE
        if mountsPlatformView, context.platform.opensDirectly(id: self.id),
           trust == .app || (context.permitsSandbox(self.id, document: document, trust: trust, assets: images != nil || models != nil) &&
                             media == nil && (layers == nil || context.sandboxHost == .skinDrawer) && mediaMeasure == nil && hostTextRegistry == nil) {
            let destination = Destination { [self] page, _, values, _ in
                if requests != nil { try base.bind(page, document: document, trust: trust) }
                let host = LoomMacPageView(page: page, document: document, context: base, values: values, frame: frame, images: delivery(page, document), media: media, mediaMeasure: mediaMeasure, layers: layers, source: images, models: models, trust: trust, texts: hostTextRegistry, usesContextInk: usesContextInk)
                platformView = host
                try attach(host, to: page)
            }
            perform { page = try Page(self.id, destination, initialState, .init(), self) }
        }
        #else
        connect(LoomView(document: document, context: context, initialState: initialState, frame: frame, images: images,
                         models: models, media: media, layers: layers, trust: trust, startsSources: false, rendersInitially: false, hostTextRegistry: hostTextRegistry, usesContextInk: usesContextInk || document.isBlank))
        if let mediaMeasure { view.mediaMeasure = mediaMeasure }
        #endif
    }

    #if LOOM_PORTABLE
    public init(id: String?, view: LoomView, context: LoomUIContext, events: PageEvents? = nil) {
        (self.id, requests, base) = (id ?? "embedded", events, context)
        connect(view)
    }

    private func connect(_ view: LoomView) {
        if platformView !== view {
            platformView = view
            onEvent = view.onEmit
            view.onEmit = { [weak self] name, args in
                if let page = self?.page, !page.closed { page.emit(name, args) }
                else { self?.onEvent?(name, args) }
            }
        }
        let destination = Destination { [self] page, _, _, _ in
            try page.attach(view.runtime, reportsPresentation: false) { [weak self] environment in
                view.apply(environment, context: self?.base.applying(environment))
            }
            if requests != nil {
                let libraries = base.libraries
                try base.bind(page, document: view.runtime.document, trust: view.runtime.trust)
                if libraries !== base.libraries { view.runtime.adopt(libraries: view.surface.completed(base.libraries)) }
            }
        }
        perform { page = try Page(id, destination, [:], .init(), self) }
    }

    #endif

    deinit { page?.cancellationEvents = requests; page?.close() }

    #if os(macOS) && !LOOM_PORTABLE
    private func delivery(_ page: Page, _ document: Document) -> PageImages? {
        guard document.has(.image) || document.has(.media) else { return nil }
        return PageImages(page) { [weak self] name in
            guard let images = self?.platformView?.images, images.handles(name) else { return nil }
            return UInt64(bitPattern: Int64(images.contentIdentity(name).hashValue))
        }
    }

    private func attach(_ host: LoomMacPageView, to page: Page) throws {
        try page.attach(host.session) { [weak self] environment in
            host.apply(environment, context: self?.base.applying(environment))
        }
    }

    private func reload(_ host: LoomMacPageView, context: LoomUIContext, document: Document, _ bindRows: ((any LoomPageView) -> Void)?) {
        guard let old = page?.session, old.document != document else { return update(context: context) }
        guard context.platform.opensDirectly(id: id) else { onFailure?(PageFailure(.refused, .update)); return }
        let destination = Destination { [self] page, _, values, _ in
            var next = context
            if requests != nil { try next.bind(page, document: document, trust: old.trust) }
            try host.replace(document, on: page, context: next, values: values, images: delivery(page, document))
            base = next
            try attach(host, to: page)
            bindRows?(host)
        }
        perform {
            let typing = host.hostedTyping
            page = try Page(id, destination, LoomReloadState.slots(of: old), .init(), self)
            if hasStarted { startSources() }
            host.updateNow()
            if let typing { host.resume(typing) }
        }
    }

    static var currentEnvironment: LoomApp.Environment { .init(direction: LoomPlatformView.interfaceRightToLeft ? .rightToLeft : .leftToRight, reducedMotion: LoomAccessibilityDisplay.reduceMotion()) }
    #endif

    public func startSources() {
        hasStarted = true
        #if LOOM_PORTABLE
        if platformView?.playbackActive == true { (view?.runtime ?? page?.session)?.activateSources() }
        #else
        if platformView?.playbackActive == true { page?.session?.activateSources() }
        (platformView as? LoomMacPageView)?.apply(Self.currentEnvironment, context: nil)
        #endif
    }

    @discardableResult public func handle(_ name: String, _ arguments: [LoomApp.Value] = [], directInput: Bool = false) -> Bool {
        #if LOOM_PORTABLE
        view?.handle(name, arguments, directInput: directInput) ?? page?.session?.handle(name, arguments, directInput: directInput) ?? false
        #else
        page?.session?.handle(name, arguments, directInput: directInput) ?? false
        #endif
    }
    public func value(of slot: String) -> LoomApp.Value? { platformView?.rowSession?.value(of: slot) }

    public func listHeight(measureOutside: LoomApp.Value?) -> CGFloat {
        var reply = page?.session?.handle?.observe([.string("listHeight"), measureOutside ?? .null, .bool(measureOutside?.isTruthy == true)])
        return CGFloat(reply?.double() ?? 0)
    }

    public func update(context: LoomUIContext, themeOnly: Bool = false) {
        let apply = { [self] in
            if themeOnly { base.theme = context.theme }
            else {
                var next = context
                if requests != nil, let page, let session = page.session { try next.bind(page, document: session.document, trust: session.trust) }
                base = next
            }
            #if LOOM_PORTABLE
            if themeOnly { view.update(theme: context) }
            else { view.update(context: base); view.runtime.restoreDeferredFlush() }
            #else
            (platformView as? LoomMacPageView)?.apply(Self.currentEnvironment, context: base)
            #endif
        }
        perform {
            if let page, !page.closed { try page.updateHost(apply) }
            else { try apply() }
        }
    }

    #if LOOM_PORTABLE
    public func reload(context: LoomUIContext, document: Document, preservingInteraction: Bool = true, bindLazyRowResources: ((any LoomPageView) -> Void)? = nil) {
        guard let view else { onFailure?(PageFailure(.unavailable, .update)); return }
        let old = view.runtime
        var context = context
        if requests != nil, old.document == document, let page {
            do { try context.bind(page, document: document, trust: old.trust) }
            catch { onFailure?(PageFailure(.refused, .update)); return }
        }
        if preservingInteraction { view.reload(context: context, document: document, bindLazyRowResources: bindLazyRowResources) }
        else { view.update(context: context, document: document, bindLazyRowResources: bindLazyRowResources) }
        base = context
        if view.runtime !== old { page?.close(); page = nil; connect(view) }
    }
    #else
    public func reload(context: LoomUIContext, document: Document, preservingInteraction: Bool = true, bindLazyRowResources: ((any LoomPageView) -> Void)? = nil) {
        if let host = platformView as? LoomMacPageView { reload(host, context: context, document: document, bindLazyRowResources) }
    }
    #endif

    private func perform(_ body: () throws -> Void) {
        do { try body() }
        catch let error as PageFailure { onFailure?(error) }
        catch { onFailure?(PageFailure(.transport, .open)) }
    }

    public func set(_ values: [String: LoomApp.Value]) {
        #if LOOM_PORTABLE
        if let page, !page.closed, view?.runtime.answering != true { perform { try page.setFields(values, ignoringMissing: true) } }
        else { for (name, value) in values { view?.set(name, value) } }
        #else
        if let page, !page.closed { perform { try page.setFields(values, ignoringMissing: true) } }
        #endif
    }

    public func action(_ page: Page, name: String, arguments: [LoomApp.Value]) { onEvent?(name, arguments) }
    public func ready(_ page: Page) {
        guard !wasReady else { return }
        wasReady = true
        onReady?()
    }
    public func needRows(_ page: Page, list: String, after: RowID?, limit: Int) { onEvent?("needRows", [.string(list), after.map(LoomApp.Value.string) ?? .null, .int(limit)]) }
    public func call(_ page: Page, request: Request, library: String, function: String, arguments: [LoomApp.Value]) {
        guard let requests else { return perform { try page.reply(to: request, result: .failure(PageFailure(.unavailable, .call))) } }
        requests.call(page, request: request, library: library, function: function, arguments: arguments)
    }
    public func cancel(_ page: Page, request: Request) { requests?.cancel(page, request: request) }
    public func mediaNeeded(_ page: Page, ticket: Ticket, source: String, request: MediaRequest) {
        let update: (LoomPixelImage?, Bool) -> Void = { [weak page, weak ticket] image, animated in
            guard let ticket else { return }
            if Thread.isMainThread { page?.deliver(ticket, picture: image, animated: animated) }
            else { DispatchQueue.main.async { page?.deliver(ticket, picture: image, animated: animated) } }
        }
        let images = platformView.images, transforms = images?.appliesTransforms(source) == true
        let load = transforms ? images?.loadImage(source, size: request.size, scale: request.scale, options: request.options, update: update)
            : images?.loadImage(source, size: request.size, scale: request.scale, update: update)
        ticket.provider = load
        if load == nil, ticket.pending { try? page.deliver(ticket, result: .failure(PageFailure(.missing, .deliver))) }
    }
    public func mediaReleased(_ page: Page, ticket: Ticket) {
        ticket.provider?.cancel()
        ticket.provider = nil
    }
    public func failed(_ page: Page, failure: PageFailure) { onFailure?(failure) }
}
