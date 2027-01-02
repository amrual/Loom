import Foundation
import LoomGeometry

#if LOOM_PORTABLE || DEBUG
public final class LoomLayoutSession {
    public let runtime: LoomRustSession
    public let engine: LoomHostLayout
    public var keptElements: [Element] = []
    public private(set) var rowGeneration = 0
    public private(set) var lastUpdate: TimeInterval = 0
    package var moveCurve: LoomCurve?
    public var flushed: ((_ result: UpdateResult, _ animation: Double) -> Void)?
    public var structuralAnimation: Double { didSet { runtime.pageSession?.setStructuralAnimation(structuralAnimation) } }
    private var asked: LoomCurve?
    public private(set) var askedMotion: (duration: Double, curve: LoomCurve?) = (0, nil)
    public var nextCurve: LoomCurve?
    public var hostRules = LoomHostRules()
    public var followsLists = false, listsChanged = false
    private let visibleRowsOnly: Bool
    private var margins: LoomRowMargins
    private var layoutScale: CGFloat?
    private var fonts = LoomTextShapers.revision
    public var awaitsRows: Bool { engine.awaitsRows }
    private var openingStep = 0

    public init(document: Document, state: [String: Value] = [:], measurer: TextMeasurer,
                environment: LoomEnvironment? = nil, libraries: LoomLibraries? = nil,
                trust: LoomTrust = .untrusted, maximumElements: Int = LoomRuntimeLimits.elements, visibleRowsOnly: Bool = false,
                windowClock: (now: () -> Double, media: () -> Double, elapsed: () -> Double)? = nil, imageSizes: ((String) -> CGSize?)? = nil, pageRules: String? = nil) {
        self.visibleRowsOnly = visibleRowsOnly
        margins = LoomRowMargins(document)
        structuralAnimation = document.meta["structuralAnimation"]?.asFiniteDouble ?? 0
        runtime = LoomRustSession(document: document, environment: environment, initialState: state,
                              lazy: visibleRowsOnly, libraries: libraries ?? .standard, trust: trust, maximumElements: maximumElements,
                              spanTextLayout: measurer as? LoomSpanTextLayout, imageSizes: imageSizes, text: measurer, drawsPins: true, windowClock: windowClock, pageRules: pageRules, mode: .platform)
        engine = LoomHostLayout(measurer: measurer)
        engine.fractionalFrames = document.usesFractionalFrames
    }

    public static var standardLazyMargin: CGFloat { LoomRowMargins.standard }

    public var lazyMargin: CGFloat? { get { margins.list } set { margins.list = newValue } }

    public func size(maxWidth: CGFloat) -> CGSize {
        prepareLayout()
        asked = nextCurve
        runtime.restoreDeferredFlush()
        _ = update()
        for list in runtime.lazyForEaches where list.children.isEmpty && list.rowCount > 0 { _ = runtime.realize(list, row: 0) }
        return engine.measurePage(runtime, CGSize(width: LoomChildDocumentPolicy.measurementWidth(maxWidth), height: .infinity))
    }

    private func prepareLayout() {
        if let layoutScale, layoutScale != engine.scale {
            runtime.root.invalidateSubtreeLayout()
        }
        layoutScale = engine.scale
        guard fonts != LoomTextShapers.revision else { return }
        fonts = LoomTextShapers.revision
        let asksAgain = engine.measurer.forgetShapes()
        if runtime.invalidate(where: engine.measurer.isOutdated) || asksAgain { runtime.refreshEnvironment() }
    }

    public func insetTopLists(by inset: CGFloat, atTop: (Element) -> Bool) -> (list: Element?, changed: Bool) {
        var changed = Set<ObjectIdentifier>()
        func fit(_ e: Element, _ top: CGFloat) -> Element? {
            if e.style.hidden { return nil }
            if e.isPager {
                let pages = e.layoutChildren
                guard !pages.isEmpty else { return nil }
                let selected = pages[e.selectedPage]
                let list = fit(selected, top)
                for page in engine.pagesToShape(in: e) where page !== selected {
                    _ = fit(page, list == nil ? 0 : top)
                }
                return list
            }
            if e.kind == .scroll {
                guard atTop(e) else { return nil }
                if !e.hasStyleContentInsets, e.contentInsetTop != top {
                    e.contentInsetTop = top
                    e.invalidateLayout()
                    changed.insert(ObjectIdentifier(e))
                }
                return e
            }
            for child in e.children where e.hostsChosenAlternative(child) {
                if let list = fit(child, top) { return list }
            }
            return nil
        }
        let list = fit(runtime.root, inset)
        return (list, !changed.isEmpty)
    }

    public func layout(in viewport: CGSize) -> Element {
        prepareLayout()
        (asked, nextCurve) = (nextCurve, nil)
        let result = update(followsLists: followsLists)
        askedMotion = (result.animation, result.animationCurve)
        lastUpdate = LoomHostClock.now
        if result.changesChildren { rowGeneration &+= 1 }
        let tracks = result.needsLayout && (asked != nil || structuralAnimation > 0)
        if tracks { engine.leftPlaces = [] }
        if engine.placePage(runtime, in: viewport, keeping: keptElements, later: hostRules.buildsRowsAheadLater, step: openingStep, margin: lazyMargin, rowKeep: hostRules.rowKeep, curve: asked), runtime.hasPendingChanges { flush() }
        openingStep = 0
        announce(result, rowsChanged: result.changesChildren || engine.rowsResized)
        return runtime.root
    }

    private func announce(_ result: UpdateResult, rowsChanged: Bool) {
        let places = engine.leftPlaces ?? []
        engine.leftPlaces = nil
        guard asked != nil || !places.isEmpty || !result.removed.isEmpty else { return }
        let grows = places.contains { $0.element.kind == .textField && $0.element.frame.height != $0.frame.height }
        let change = LoomUpdateChange(result, isForced: false, rowsChanged: rowsChanged, fieldsChanged: grows, holdsStill: false, requested: asked?.duration, structuralDuration: structuralAnimation)
        guard change.duration > 0 else { return }
        moveCurve = LoomUpdateChange.curve(asked, duration: change.duration)
    }

    public func realizeAllRows(containing kinds: Set<NodeKind>) {
        var visited = Set<ObjectIdentifier>()
        while true {
            let pending = runtime.lazyForEaches.filter { visited.insert(ObjectIdentifier($0)).inserted }
            guard !pending.isEmpty else { return }
            for rows in pending where template(rows, contains: kinds) {
                runtime.show(rows)
                rows.orderRealizedRows()
            }
        }
    }

    private func template(_ rows: Element, contains kinds: Set<NodeKind>) -> Bool {
        let nodes = runtime.document.nodes
        var visited = Set<Int32>()
        func contains(_ index: Int32) -> Bool {
            guard visited.insert(index).inserted else { return false }
            let node = nodes[Int(index)]
            return kinds.contains(node.kind) || node.children.contains(where: contains)
        }
        return contains(rows.node)
    }

    @discardableResult
    private func update(followsLists: Bool = false) -> UpdateResult {
        let lists = followsLists ? LoomListStamps(runtime) : nil
        let result = flush()
        if lists?.differ(in: runtime) == true { listsChanged = true }
        if visibleRowsOnly, runtime.realizeRevealedRows() { flush() }
        return result
    }

    @discardableResult
    private func flush() -> UpdateResult {
        let result = runtime.flush()
        if result.animation > asked?.duration ?? 0 { asked = LoomUpdateChange.curve(result.animationCurve, duration: result.animation) }
        flushed?(result, LoomUpdateChange(result, isForced: false, rowsChanged: result.changesChildren, fieldsChanged: false, holdsStill: false, requested: asked?.duration, structuralDuration: structuralAnimation).duration)
        return result
    }

    public func buildMoreRows() { openingStep = max(openingStep, 1) }
    public func buildAllRows() { openingStep = 2 }
}
#endif
