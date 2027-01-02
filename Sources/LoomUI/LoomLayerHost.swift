import CLoomBridge
import CLoomMacDisplay
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA

extension LoomLayerHost: LoomHitWalkHost {
    static func localPose(_ e: Element) -> LoomTransform3D? { LoomPluginLayerPose.local(e, e.style, pose: true).map(LoomTransform3D.init) }
    func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)? { runtime.pageHit(p, match).map { ($0.element, $0.local) } }
}

public final class LoomLayerHost: LoomRuntimeDelegate {
    public let layer: LoomLayerHostRootLayer
    public let runtime: LoomRustSession
    public var textSystem: TextSystem { pipeline.textSystem }
    public var layoutEngine: LoomHostLayout { pipeline.layoutEngine }
    public var onEmit: ((String, [Value]) -> Void)?
    public var onUpdate: (() -> Void)?
    public var onIntrinsicSizeChange: ((CGSize) -> Void)?
    public var intrinsicSize: CGSize { cycle.intrinsicSize }
    public private(set) var renderPasses = 0

    let pipeline: LoomPipeline
    let content = LoomPlaneLayer.make()
    private lazy var page = LoomRustLayerPage(self)
    weak var foregroundSlot: LoomLayerHostSlot?, contentSlot: LoomLayerHostSlot?
    var renderer: LoomPageLayers { pipeline.renderer }
    private var appliedTheme: LoomTheme
    public var theme: LoomTheme { didSet { applyTheme() } }
    private var tokens: LoomDocumentTokenState
    private var cycle = LoomHostedDocumentCycle()
    private var committed: Bool { cycle.isCommitted }

    public init(document: Document, theme: LoomTheme = .light, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:],
                size: CGSize = .zero, libraries: LoomLibraries = .standard, images: LoomImageSource? = nil, layers: LoomHostedLayerFactory? = nil,
                trust: LoomTrust = .untrusted, scale: CGFloat? = nil, startsSources: Bool = true, rendersInitially: Bool = true,
                hostTextRegistry: LoomHostText? = nil) {
        layer = LoomLayerHostRootLayer()
        self.theme = theme
        tokens = LoomDocumentTokenState(document: document, initialState: initialState)
        let theme = theme.applyingDocumentTokens(document.meta, state: tokens.value)
        appliedTheme = theme
        let pipeline = LoomPipeline(document: document, theme: theme, renderer: .init(theme: theme, root: content), trust: trust, images: images, hostedLayers: layers,
                                    hostTextRegistry: hostTextRegistry, fractionalFrames: false, scale: scale ?? LoomMainScreen.scale ?? 2)
        self.pipeline = pipeline
        runtime = LoomRustSession(document: document, environment: environment, initialState: LoomAccessibilityDisplay.seeded(initialState, for: document), lazy: false, libraries: libraries, trust: trust,
                              imageSizes: { [weak textSystem = pipeline.textSystem] name in textSystem?.naturalImageSize(name) },
                              text: pipeline.textSystem)
        let renderer = pipeline.renderer
        LoomAccessibilityDisplay.adopt(runtime)
        if let environment = environment as? ContextEnvironment { (environment.theme, environment.textSystem) = (theme, pipeline.textSystem) }
        layer.host = self
        layer.anchorPoint = .zero
        layer.bounds = CGRect(origin: .zero, size: size)
        content.prepareLoomContent()
        setScale(pipeline.scale)
        layer.addSublayer(content)
        renderer.onInlineMedia = { [weak self] in self?.syncPlayback() }
        renderer.onMediaPlaybackEvent = { [weak self] element, event in
            if let self, let action = element.style.onChange { self.runtime.perform(action: action, on: element, arguments: [event]) }
        }
        runtime.delegate = self
        renderer.loadShaders(of: document) { [weak self] in self?.rebuild() }
        if startsSources { runtime.activateSources() }
        if rendersInitially { update(force: true) }
    }

    public convenience init(document: Document, context: LoomUIContext, initialState: [String: Value] = [:], size: CGSize = .zero,
                            images: LoomImageSource? = nil, layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted, scale: CGFloat? = nil,
                            startsSources: Bool = true, rendersInitially: Bool = true, hostTextRegistry: LoomHostText? = nil) {
        self.init(document: document, theme: context.theme, environment: ContextEnvironment(context), initialState: initialState, size: size,
                  libraries: context.libraries, images: images, layers: layers, trust: trust, scale: scale, startsSources: startsSources,
                  rendersInitially: rendersInitially, hostTextRegistry: hostTextRegistry)
    }

    deinit {
        let teardown = { [runtime, content] in
            runtime.delegate = nil
            runtime.stopSources()
            runtime.cancelScheduledActions()
            content.removeFromSuperlayer()
        }
        if Thread.isMainThread { teardown() } else { DispatchQueue.main.async(execute: teardown) }
    }

    public var size: CGSize {
        get { layer.bounds.size }
        set { if layer.bounds.size != newValue { setBounds(newValue); refresh() } }
    }

    private func setBounds(_ size: CGSize) { LoomLayerTransaction.still { layer.bounds = CGRect(origin: .zero, size: size) } }
    public var sizesToFit = false { didSet { if sizesToFit != oldValue { refresh() } } }
    public var fittingWidth: CGFloat? { didSet { if fittingWidth != oldValue { refresh() } } }
    private func setScale(_ scale: CGFloat) { layer.contentsScale = scale; content.contentsScale = scale }
    public var scale: CGFloat {
        get { pipeline.scale }
        set {
            guard newValue > 0, pipeline.setScale(newValue, root: runtime.root) else { return }
            setScale(newValue)
            refreshImageSizes()
            if committed { update(force: true) }
        }
    }

    public var backgroundToken: String? { didSet { applyBackground() } }
    private func applyBackground() { content.backgroundColor = backgroundToken.flatMap { appliedTheme.colorOrNil(.token($0)) } }
    public var images: LoomImageSource? {
        get { textSystem.images }
        set {
            guard newValue !== images else { return }
            pipeline.renderer.images = newValue
            textSystem.images = newValue
            refreshImageSizes()
            rebuild()
        }
    }

    public var hostedLayers: LoomHostedLayerFactory? { get { pipeline.renderer.hostedLayers } set { pipeline.renderer.hostedLayers = newValue; rebuild() } }

    public var playsMedia = false { didSet { if playsMedia != oldValue { syncPlayback() } } }
    public var hasPendingUpdate: Bool { cycle.isScheduled || runtime.hasPendingChanges }
    public func updateNow() { update(force: !committed) }
    public func fittingSize(for proposal: CGSize = CGSize(width: CGFloat.infinity, height: .infinity)) -> CGSize {
        if !Thread.isMainThread { return LoomHostedDocumentCycle.fitted(layoutEngine.proposedSize(runtime, proposal)) }
        if runtime.hasPendingChanges { updateNow() }
        return measure(proposal)
    }

    private var hosted: LoomHostedDocument<LoomLayerHost> { LoomHostedDocument(runtime: runtime, host: self) }
    public func element(id: String) -> Element? { hosted.element(id: id) }
    public func frame(of element: Element) -> CGRect { element.layoutFrameInRoot }
    public func element(at point: CGPoint, where match: (Element) -> Bool = { _ in true }) -> Element? { hosted.hit(point, where: match)?.element }
    public func takesClick(at point: CGPoint) -> Bool { hosted.takesClick(at: point) }

    @discardableResult
    public func click(at point: CGPoint) -> Bool { hosted.click(at: point) }
    public func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value]) { onEmit?(name, args) }
    public func loomRuntimeWillScheduleActions(_ runtime: LoomRustSession) {}

    public func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) { if cycle.schedule() { updateLater() } }
    private func updateLater(force: Bool = false) {
        DispatchQueue.main.async { [weak self] in
            guard let self, self.cycle.isScheduled else { return }
            self.update(force: force)
        }
    }

    func rootLayerDidLayout() { if cycle.needsUpdate(for: layer.bounds.size, sizesToFit: sizesToFit) { update(force: false) } }
    private func refresh() { if committed { update(force: false) } }
    private func refreshImageSizes() { if runtime.readsImageSizes { runtime.refreshEnvironment() } }
    func rebuild() {
        guard committed else { return }
        page.reset()
        runtime.invalidateAllLayout()
        update(force: true)
    }

    private func applyTheme() {
        tokens.read(from: runtime)
        let next = theme.applyingDocumentTokens(runtime.document.meta, state: tokens.value)
        let old = appliedTheme
        if let environment = runtime.environment as? ContextEnvironment {
            environment.theme = next
            if !next.sameFonts(old) { runtime.refreshEnvironment() }
        }
        appliedTheme = next
        defer { refreshImageSizes() }
        applyBackground()
        textSystem.theme = next; textSystem.reset(); pipeline.renderer.theme = next
        if committed { page.reset(); update(force: true) }
    }

    private func syncPlayback() {
        let renderer = pipeline.renderer
        renderer.layerHostShown = playsMedia
        renderer.updateHostedVisibility()
        guard renderer.hasPlayableMedia else { return }
        renderer.updateInlinePlayback(visible: playsMedia ? content.bounds : nil)
    }

    func update(force requestedForce: Bool) {
        guard Thread.isMainThread else { _ = cycle.schedule(); return updateLater(force: requestedForce) }
        guard !cycle.isUpdating else { return }
        if tokens.isStale(in: runtime) { applyTheme() }
        let force = cycle.begin(force: requestedForce)
        defer { cycle.end() }
        let result = runtime.flush()
        let measured = cycle.measures(width: fittingWidth, changed: force || result.needsLayout) ? measure() : intrinsicSize
        let size = sizesToFit ? measured : layer.bounds.size
        if size != layer.bounds.size { setBounds(size) }
        let pass = cycle.pass(force: force, needsLayout: result.needsLayout, removes: !result.removed.isEmpty, size: size, contentFrame: content.frame,
                              animation: result.animation)
        guard page.present(size, layout: pass.laysOut) else { return }
        if pass.renders || !result.changed.isEmpty { renderPasses += 1 }
        foregroundSlot?.align()
        if pipeline.renderer.hasPlayableMedia { syncPlayback() }
        let changedIntrinsic = cycle.commit(measured: measured)
        if cycle.isScheduled { updateLater() }
        if changedIntrinsic { onIntrinsicSizeChange?(measured) }
        contentSlot?.onScrollPathsChange?()
        onUpdate?()
    }
}

extension LoomMacDisplay {
    func bindPageLayers(passthrough: Bool = false) -> () -> Void {
        bindCaptureMasks()
        detachInline = { ($0 as? LoomInlineEmoji)?.removeAll() }
        return bindShaders(passthrough: passthrough)
    }
}

private func cleanupTimer(_ deadline: Double, _ fire: @escaping () -> Void) -> Timer {
    let timer = Timer(fire: Date(timeIntervalSince1970: deadline), interval: 0, repeats: false) { _ in fire() }
    RunLoop.main.add(timer, forMode: .common); return timer
}

private extension Element {
    func forEachName(where isWanted: (Element) -> Bool, _ body: (Element, UInt32) -> Void) {
        var seen: [UInt64: UInt32] = [:]
        func visit(_ element: Element, _ outer: UInt32) {
            let row = outer != 0 ? outer : element.parent?.kind == .forEach ? UInt32(truncatingIfNeeded: (element.locals.last?.asInt ?? -1) + 1) : 0
            let name = row << 12, key = UInt64(UInt32(bitPattern: element.node)) << 32 | UInt64(name)
            let place = seen[key, default: 0]
            seen[key] = place + 1
            if isWanted(element) { body(element, name | place & 4095) }
            element.children.forEach { visit($0, row) }
        }
        visit(self, 0)
    }
}

final class LoomRustLayerPage {
    private unowned let host: LoomLayerHost
    private var cleanup: Timer? { didSet { oldValue?.invalidate() } }
    private var frames: LoomFrameLink?, deadline = Double.infinity
    private let root = LoomPlaneLayer.make(), display: LoomMacDisplay, finishShaders: () -> Void
    private var resources = 0, session: LoomRustSession?, parts: [UInt64: (LoomLayer, Element?)] = [:]
    private var bytes = [UInt8](repeating: 0, count: 4096)

    init(_ host: LoomLayerHost) {
        self.host = host
        display = LoomMacDisplay(root: root, enabled: true)
        finishShaders = display.bindPageLayers()
        display.resourceContent = { [weak self] in self?.resource($0, $1, $2, $3, $4, $5) }
        host.content.addSublayer(display.lowerRoot); host.content.addSublayer(root)
    }

    func reset() { session = nil; frames = nil; cleanup = nil; resources += 1 }

    func present(_ size: CGSize, layout: Bool) -> Bool {
        let runtime = host.runtime, text = host.textSystem, scale = text.scale
        func fail(_ detail: String) -> Bool { runtime.document.refused("draw.layer", "present", detail); reset(); return false }
        let flags = 16 | 1024 | (text.theme.isDark ? 1 : 0) | (host.layoutEngine.rightToLeft ? 2 : 0)
        let values: [Value] = [.double(size.width), .double(size.height), .double(Date().timeIntervalSince1970), .int(1), .double(scale), .int(flags), .null, .int(resources)]
        guard let current = runtime.pageSession, let page = current.handle else { return fail("open") }
        guard current.render(values, [], theme: session === current ? nil : (LoomRustSession.colors(text.theme, layer: true), .null)) else { return fail("advance") }
        session = current
        if layout {
            guard var frames = page.observe([.string("openingFrames")]), runtime.root.adoptPageFrames(&frames, pose: { LoomLayerHost.notePose($0, LoomLayerHost.localPose($0) != nil) }), frames.isAtEnd else { return fail("openingFrames") }
        }
        LoomLayerTransaction.begin(animated: false); defer { LoomLayerTransaction.commit() }
        let upper = host.pipeline.renderer.raisedHost?() ?? host.content
        if display.upperRoot.superlayer !== upper { upper.addSublayer(display.upperRoot) }
        for plane in [host.content, display.lowerRoot, root, display.upperRoot] { plane.frame = CGRect(origin: .zero, size: size); plane.contentsScale = scale }
        if display.present(page: page.id, scale: scale, routes: nil, count: 0) == .fallback { return fail(display.fallbackReason ?? "display") }
        finishShaders()
        let motion = page.motion
        deadline = motion.map { $0.flags & 1 == 0 ? $0.deadline : 0 } ?? .infinity
        let draw = { [weak self] in
            guard let self, self.deadline <= Date().timeIntervalSince1970, !self.host.hasPendingUpdate else { return }
            _ = self.present(self.host.size, layout: false)
        }
        cleanup = (motion?.flags ?? 0) & 128 != 0 ? cleanupTimer(deadline, draw) : nil
        if !deadline.isFinite || cleanup != nil { frames = nil }
        else if frames == nil { frames = LoomScreenFrames.shared.link { _ in draw() } }
        for (id, part) in parts where part.0.superlayer == nil {
            if part.1 == nil { part.0.endShading() } else { host.pipeline.renderer.unhost(part.0) }
            parts[id] = nil
        }
        if layout {
            runtime.root.forEachName(where: { !$0.style.id.isEmpty || $0.style.animation > 0 }) { element, ordinal in
                let layers = display.layers(page: page.id, node: UInt32(bitPattern: element.node), ordinal: ordinal)
                guard let plane = layers.first else { element.renderObject = nil; return }
                let mounts = element.kind == .media || element.kind == .particles
                element.renderObject = mounts ? sequence(first: plane, next: { $0.sublayers?.first }).first { $0 is LoomLayer } ?? plane : plane
                guard element.style.animation > 0, layers.count == 1, let parent = plane.superlayer, CATransform3DIsIdentity(plane.transform) else { return }
                let target = parent.convert(element.layoutFrameInRoot, from: root)
                guard target != plane.frame else { return }
                let curve = element.style.animationCurve ?? LoomCurve(kind: .timing("default"), duration: min(element.style.animation, LoomLimits.of(runtime.trust).duration), delay: 0)
                LoomCurve.place(plane, in: target, curve: curve)
            }
        }
        return true
    }

    private func resource(_ kind: LoomMacResource, _ id: UInt64, _ instance: UInt32, _ frame: CGRect, _ textFlags: UInt32, _ shader: LoomShaderList?) -> Any? {
        guard let page = session?.handle else { return nil }
        let result = loom_page_element_into(page.id, instance, &bytes, bytes.count)
        guard result.state == 0, let raw = result.id == 0 ? bytes : (try? result.bytes()) else { return nil }
        var reader = LoomRustReader(raw, count: result.length), style = Style()
        let pipeline = host.pipeline, key = id << 8 | UInt64(kind.rawValue), old = parts[key]?.0
        if kind == .shader, raw.first == 255, let layer = pipeline.renderer.pageShader(&reader, shader, size: frame.size, reusing: old) {
            parts[key] = (layer, nil); return layer
        }
        if kind == .control {
            let layer = old ?? LoomLayer()
            layer.bounds.size = frame.size
            guard pipeline.renderer.applyEmitter(layer, &reader) else { return nil }
            parts[key] = (layer, nil)
            return layer
        }
        if kind == .media, let element = reader.hostedLeaf(size: frame.size) {
            let layer = old ?? LoomLayer()
            layer.owner = element
            layer.bounds.size = frame.size
            pipeline.renderer.hostMedia(element, layer)
            (layer.hosted as? LoomHostedPlaybackLayer)?.tell({ [weak host] in host?.runtime }, as: id)
            parts[key] = (layer, element)
            return layer
        }
        if kind == .text || kind == .picture, let leaf = reader.readLeaf(into: &style),
           let paint = pipeline.renderer.leaf(pipeline.textSystem, kind, style, leaf.font, leaf.foreground, frame.size, textFlags) { return paint }
        host.runtime.document.refused("draw.layer.\(kind)", "resource", String(instance))
        return nil
    }
}
