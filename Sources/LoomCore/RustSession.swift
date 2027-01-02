import CLoomBridge
import LoomGeometry
import Foundation
import LoomBridge

package let loomRustControls = true

package protocol LoomRustSessionHost: AnyObject {
    var reason: String? { get set }
    var leasedLists: [Int32] { get }
    func answer(_ kind: UInt32, _ request: LoomRustReader) -> [UInt8]?
    func finishPageRows() -> Bool
    func captureMoves(_ event: [Value])
    func actionStarts()
    func prepareTail(spans: [Value])
}

package struct LoomPageScope {
    package let generation, revision, presented: UInt64
    package let identity: UInt64?
    package let index: Int?

    fileprivate init(_ bytes: [UInt8], element: Bool) throws {
        var reader = LoomRustReader(bytes)
        guard let page = reader.integer(8), let current = reader.integer(8), let shown = reader.integer(8), page != 0, shown <= current else { throw LoomBridgeError.failed }
        (generation, revision, presented) = (page, current, shown)
        (identity, index) = element ? (reader.integer(8), reader.count()) : (nil, nil)
        guard reader.isAtEnd, !element || identity != nil && index != nil else { throw LoomBridgeError.failed }
    }

    fileprivate var version: [Value] { [.int(Int(truncatingIfNeeded: generation)), .int(Int(truncatingIfNeeded: revision))] }
}

package extension LoomBridgeObject {
    func scope(presented: Bool = false) throws -> LoomPageScope { try LoomPageScope(observation(presented ? [.string("scope"), .bool(true)] : [.string("scope")]), element: false) }
    func resolve(_ scope: LoomPageScope, name: String? = nil) throws -> LoomPageScope {
        let parent = scope.identity.map { Value.int(Int(truncatingIfNeeded: $0)) } ?? .null
        return try LoomPageScope(observation([.string("scope")] + scope.version + [parent, name.map(Value.string) ?? .null]), element: true)
    }
    func present(_ scope: LoomPageScope, success: Bool) throws -> LoomPageScope {
        try LoomPageScope(use { Self.advance($0, [.string("present")] + scope.version + [.bool(success)]) }.bytes(), element: false)
    }

    private static func advance(_ id: UInt64, _ command: [Value]) -> LoomBridgeAnswer {
        let bytes = Array("LPS1".utf8) + LoomRustPacket(.list(command)).bytes
        return loom_page_advance(id, bytes, bytes.count)
    }
    static func open(_ kind: String) -> LoomBridgeObject? { try? LoomBridgeObject(advance(0, [.string(kind)])) }
    func tell(_ command: [Value]) -> LoomRustReader? { try? LoomRustReader(use { Self.advance($0, command) }.bytes()) }

    func observe(_ command: [Value]) -> LoomRustReader? { try? LoomRustReader(observation(command)) }
    func observation(_ command: [Value]) throws -> [UInt8] {
        let bytes = LoomRustPacket(.list(command)).bytes
        #if DEBUG
        LoomAccessibilityRole.crossing?("loom_page_observe", String(decoding: bytes, as: UTF8.self))
        #endif
        return try use { loom_page_observe($0, bytes, bytes.count) }.bytes()
    }
}

package protocol LoomStepFollower: AnyObject {
    func willStep()
}

public typealias LoomRule = LoomRules
public class LoomRules {
    public let document: Document
    public var imageSizes: ((String) -> CGSize?)?
    public var onEmit: ((String, [Value]) -> Void)?
    fileprivate let environment: LoomEnvironment?
    private let functions: [(([Value]) -> Value)?]
    package private(set) var pageSession: LoomRustSession?

    public convenience init(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], libraries: LoomLibraries? = nil, trust: LoomTrust) {
        self.init(document, environment, initialState, libraries, trust, libraries?.resolve(document, trust: trust))
    }

    fileprivate init(_ document: Document, _ environment: LoomEnvironment?, _ initialState: [String: Value], _ libraries: LoomLibraries?, _ trust: LoomTrust, _ bindings: LoomLibraries.Bindings?) {
        self.document = document
        self.environment = environment
        functions = bindings?.pure ?? []
        pageSession = LoomRustSession(document, trust, libraries, initialState: initialState, rule: self)
    }

    fileprivate func answer(_ name: String, _ args: [Value]) -> Value? {
        guard let i = document.functions.firstIndex(of: name), functions.indices.contains(i), let body = functions[i] else { return .null }
        if let page = self as? LoomTestPage, let query = LoomStandardLibrary.scopedPluginQueries[name] { return query(args, page.origin) }
        return LoomStandardLibrary.environmentQueries[name]?(args, environment) ?? body(args)
    }

    public func set(_ name: String, _ value: Value) { if let slot = document.slot(named: name) { pageSession?.send([.int(0), .int(slot), value]) } }

    @discardableResult public func handle(_ name: String, _ args: [Value] = []) -> Bool {
        document.handlers.contains { $0.name == name } && pageSession?.deliver([.int(1), .string(name), .list(args)]) != nil
    }

    public func value(of name: String) -> Value? { document.slot(named: name).flatMap { pageSession?.read($0) } }
    public func run(_ name: String, _ args: [Value] = [], reading slot: String) -> Value? {
        if onEmit != nil { return handle(name, args) ? value(of: slot) : nil }
        guard let index = document.slot(named: slot), document.handlers.contains(where: { $0.name == name }) else { return nil }
        pageSession?.giveFonts()
        guard let session = pageSession, var answer = session.request([.string("rule"), .double(ProcessInfo.processInfo.systemUptime), .string(name), .list(args), .int(index)]),
              let deadline = answer.double(), deadline > -.infinity, let value = answer.value(), answer.isAtEnd else { return nil }
        session.schedule(deadline)
        return value
    }
    public func cancelScheduledActions() { pageSession?.cancelScheduledActions() }
}

/// A page with nothing on it, for the Rust runner in this process to ask about the pure functions
/// written in Swift. The runner asks on the thread that made the request.
public final class LoomFunctionHost: LoomRules {
    private let registry: LoomLibraries

    /// With the `environment` and `text` of a live page the runner takes its text sizes from them;
    /// without them it measures with letters of its own.
    public init(libraries: LoomLibraries, environment: LoomEnvironment? = nil, text: TextMeasurer? = nil) {
        registry = libraries
        measurer = text
        let blank = Document()
        super.init(blank, environment, [:], nil, .app, nil)
        pageSession?.text = text
    }

    private let measurer: TextMeasurer?
    public var measures: Bool { measurer != nil }

    /// What a `test` request names as its `host`; nil if the page did not open.
    public var id: UInt64? { pageSession?.handle?.id }

    // A function of text is answered as a page's binding of the same name answers it.
    fileprivate override func answer(_ name: String, _ args: [Value]) -> Value? {
        guard LoomTextMeasure.standardQueryNames.contains(name) else { return registry.callPure(name, args) }
        guard ["text.measure", "text.size", "text.drawingSize"].contains(name), LoomStandardLibrary.environmentQueries[name] == nil, let layout = environment as? LoomSpanTextLayout else { return nil }
        return LoomTextMeasure.hostMeasurement(name, args, layout: layout)
    }
}

public final class LoomTestPage: LoomRules {
    public let libraries: LoomLibraries?
    public let trust: LoomTrust
    fileprivate let bindings: LoomLibraries.Bindings?
    public weak var origin: AnyObject?
    public var onNeedsFlush: (() -> Void)?
    public fileprivate(set) var exceeded: String?
    private var tree: Element?, refusedState: [Value]?
    public private(set) var evaluations: UInt64 = 0
    public private(set) var lists: [(element: Element, count: Int)] = []
    public var hasPendingChanges: Bool { pageSession?.dirty == true }
    public init(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], libraries: LoomLibraries? = nil, trust: LoomTrust = .untrusted) {
        self.trust = trust
        self.libraries = libraries
        bindings = libraries?.resolve(document, trust: trust)
        let state = document.state.reduce(into: initialState) { if $0[$1.name] == nil { $0[$1.name] = $1.initial } }
        super.init(document, environment, state, libraries, trust, bindings)
        if pageSession == nil { refusedState = document.state.map { state[$0.name] ?? $0.initial } }
    }

    public override func value(of name: String) -> Value? {
        guard let refusedState else { return super.value(of: name) }
        return document.slot(named: name).map { refusedState[$0] }
    }

    public var root: Element! {
        if tree == nil || pageSession?.dirty == true { flush() }
        return tree
    }

    public func element(_ id: String) -> Element? {
        guard let root else { return nil }
        return root.style.id == id ? root : root.descendant(id: id)
    }

    public func flush() {
        pageSession?.flushWatches()
        guard let pageSession, pageSession.readElements() else { tree = nil; exceeded = "unable to read page"; return }
        tree = pageSession.root
        lists = pageSession.lazyForEaches.map { ($0, $0.rowCount) }
        evaluations = UInt64(pageSession.stats.evaluations)
        pageSession.dirty = false
    }

    @discardableResult public func step(by seconds: Double = 0, in size: CGSize? = nil, scale: CGFloat = 1) -> Bool {
        guard let session = pageSession, seconds.isFinite, seconds >= 0 else { return false }
        if session.windowClock == nil { session.schedule(.infinity) }
        let now = session.clock + seconds
        session.windowClock = ({ now }, { now }, { now })
        guard session.deliver([.int(2), .int(0)]) != nil else { return false }
        if let size, !session.render([.double(size.width), .double(size.height), .double(now), .int(1), .double(scale), .int(0), .null, .int(0)], []) { return false }
        flush()
        return tree != nil
    }

    public func frame(_ id: String) -> CGRect? { element(id)?.frame }

    public func perform(action: Int32, on element: Element?, arguments: [Value] = [], directInput: Bool = false) {
        pageSession?.send([.int(9), .int(Int(action)), .list(element?.actionLocals(action, arguments) ?? arguments), .string("")] + (directInput ? [.bool(true)] : []))
    }

    @discardableResult public func handle(_ name: String, _ arguments: [Value] = [], directInput: Bool) -> Bool {
        guard directInput else { return handle(name, arguments) }
        guard let handler = document.handlers.first(where: { $0.name == name }) else { return false }
        let args = handler.arguments(arguments)
        return pageSession?.deliver([.int(9), .int(Int(handler.action)), .list(args), .string(""), .bool(true)]) != nil
    }
    public var activeSubscriptions: Int { pageSession?.activeSubscriptions ?? 0 }
    public var pendingAwaitCount: Int { pageSession?.pendingAwaitCount ?? 0 }
    public var actionTimerClock: ((LoomTimerKind, Double, @escaping () -> Void) -> (() -> Void)?)?
    public func activateSources() { pageSession?.activateSources() }
    public func stopSources() { pageSession?.stopSources() }
    public func cancelPendingAwaits() { pageSession?.cancelPendingAwaits() }
    public var slots: [Value] { pageSession?.snapshot() ?? refusedState ?? [] }
    @discardableResult public func set(slot: Int, _ value: Value) -> Bool { pageSession?.send([.int(0), .int(slot), value]).contains(slot) == true }
    public func writeBinding(_ element: Element, _ value: Value, newValue: Value? = nil) {
        guard let slot = element.style.binding else { return }
        set(slot: Int(slot), value)
        if let action = element.style.onChange { perform(action: action, on: element, arguments: [newValue ?? value]) }
    }
}

public enum LoomHeadlessPage {
    public static func start(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], libraries: LoomLibraries? = nil,
                             trust: LoomTrust, defaultAwaitTimeout: Double? = nil) -> LoomTestPage? {
        let page = LoomTestPage(document: document, environment: environment, initialState: initialState, libraries: libraries, trust: trust)
        guard let session = page.pageSession else { return nil }
        if let timeout = defaultAwaitTimeout, !timeout.isFinite || timeout <= 0 || !session.setAwaitTimeout(timeout) { return nil }
        return page
    }

    public static func open(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], lazy: Bool = true,
                            libraries: LoomLibraries? = nil, trust: LoomTrust, defaultAwaitTimeout: Double? = nil) -> LoomRustSession? {
        if let defaultAwaitTimeout, !defaultAwaitTimeout.isFinite || defaultAwaitTimeout <= 0 { return nil }
        let host = LoomRustSession(document: document, environment: environment, initialState: initialState, lazy: lazy, libraries: libraries, trust: trust)
        if let defaultAwaitTimeout { host.defaultAwaitTimeout = defaultAwaitTimeout }
        return host.pageSession == nil ? nil : host
    }
}

extension LoomBridgeObject {
    package var motion: LoomRustScroll.Motion? { (try? use { loom_page_motion($0) }.bytes()).flatMap(LoomRustScroll.read) }
}

public final class LoomRustSession {
    public let document: Document
    #if DEBUG || LOOM_DIAGNOSTICS
    public private(set) var diagnostics = LoomDiagnostics.current
    #endif
    public private(set) var hasPagers = false, declinesFocus = false, hasLoadMore = false, hasGeometryBindings = false
    public private(set) var hasSwallowsScroll = false, hasDragThresholds = false, hasBusy = false
    package private(set) var hasTransitions = false, hasOpacity = false
    public private(set) var busyGeneration = 0
    public private(set) var changeCount = 0
    package private(set) var hierarchyGeneration = 0
    package private(set) var scrollTargetGeneration = 0
    package private(set) var pointerCensus: PointerCensus = []
    package var traceInput: ((String, String, [Value]) -> Void)?
    private var openingSlots: [Value]
    private var suppliedSlots: Set<String> = []
    package var pageSession: LoomRustSession? { handle == nil ? nil : self }
    package var rustOnly: Bool { LoomSwiftTrial.rustOnly && pageSession != nil }
    public var slots: [Value] { pageSession?.snapshot() ?? openingSlots }
    package func slotValue(_ slot: Int) -> Value { pageSession?.read(slot) ?? (openingSlots.indices.contains(slot) ? openingSlots[slot] : .null) }
    package var observedPageState: [Value]? {
        #if DEBUG || LOOM_DIAGNOSTICS
        if diagnostics?.onEntry != nil { return slots }
        #endif
        return nil
    }
    package func pageChanged(_ changed: [Int], animation: Double, previous: [Value]?) {
        if animation != (pendingAnimation * 1000).rounded() / 1000 { animateNextFlush(animation) }
        guard !changed.isEmpty else { return }
        changeCount &+= 1
        #if DEBUG || LOOM_DIAGNOSTICS
        if let previous {
            for slot in changed { observeState(slot, slotValue(slot), replacing: previous[slot]) }
        }
        #endif
        guard !stateChanged else { return }
        stateChanged = true
        delegate?.loomRuntimeNeedsFlush(self)
    }
    func pageEvent(_ kind: UInt8, _ name: String, _ args: [Value]) {
        #if DEBUG || LOOM_DIAGNOSTICS
        if kind == 3 || kind == 7 { observeEvent(name, args, handled: kind == 7) }
        #endif
        if kind == 3 { delegate?.loomRuntime(self, emitted: name, args: args) }
        if kind == 8 { lastActionError = name }
    }
    private var pageRefused = false
    public private(set) var root: Element!
    public weak var delegate: LoomRuntimeDelegate?
    weak var documentScope: LoomDocumentScope?
    public var environment: LoomEnvironment?
    public var libraries: LoomLibraries? { didSet { resolveHost(replacingScope: oldValue?.documentScope !== libraries?.documentScope) } }
    private var storedTrust: LoomTrust = .untrusted
    public var trust: LoomTrust {
        get { storedTrust }
        set {
            let oldValue = storedTrust
            let isScoped = documentScope != nil || libraries?.documentScope != nil
            let previous = oldValue != newValue && (isScoped || document.uses(.reveal)) ? handle : nil
            if oldValue != newValue, let session = pageSession {
                openingSlots = session.snapshot()
                suppliedSlots = session.carriedSlots() ?? suppliedSlots
                retire()
                handle = nil
            }
            storedTrust = newValue
            if newValue == .app { exceeded = nil }
            else if oldValue == .app { resetSlotLimits() }
            resolveHost()
            if oldValue != newValue {
                openHost(previous, reopening: true, isScoped: isScoped)
                if sourcesStarted { pageSession?.activateSources() }
            }
        }
    }
    public internal(set) var exceeded: String? {
        didSet {
            guard let exceeded, exceeded != oldValue else { return }
            #if DEBUG || LOOM_DIAGNOSTICS
            diagnostics?.record("error", exceeded)
            #endif
            delegate?.loomRuntimeNeedsFlush(self)
        }
    }
    public private(set) var lastActionError: String?
    private let spanTextLayout: LoomSpanTextLayout?
    public var imageSizes: ((String) -> CGSize?)?
    package func imageSizeValue(_ name: String) -> Value { VM.imageSizeValue(imageSizes?(name)) }

    package func answer(function name: String, _ args: [Value]) -> Value? {
        document.functions.firstIndex(of: name).map { bindings?.pure[$0]?(args) ?? .null }
    }

    public var readsImageSizes: Bool { document.nodeFacts.readsImageSizes }
    private var lastActionID = 0
    var bindings: LoomLibraries.Bindings?
    private var sourcesStarted = false

    public var defaultAwaitTimeout = LoomRuntimeLimits.defaultAwaitTimeout {
        didSet { if pageSession?.setAwaitTimeout(defaultAwaitTimeout) == false { defaultAwaitTimeout = oldValue } }
    }

    public func cancelPendingAwaits() {
        release([.string("cancelAwaits")])
        cancelPageCalls()
        #if DEBUG || LOOM_DIAGNOSTICS
        diagnostics?.actionDebugger?.reset()
        #endif
    }

    @_spi(LoomTools) public func developerCall(function index: Int32, arguments: [Value]) -> Value? {
        guard (0..<document.nodeFacts.expressions).contains(Int(index)), arguments.count <= Int(UInt8.max) else { return nil }
        return pageSession?.evaluate(index, arguments)
    }

    @_spi(LoomTools) public var developerTimers: [(id: String, kind: LoomTimerKind?, key: String?)] {
        guard var reader = pageSession?.request([.string("timers")]), let count = reader.count() else { return [] }
        return (0 ..< count).compactMap { _ in
            guard let id = reader.integer(8), let kind = reader.byte().flatMap(LoomTimerKind.init(rawValue:)), let keyed = reader.byte() else { return nil }
            return ("loom-timer:" + String(id), keyed == 0 ? nil : kind, keyed == 0 ? nil : reader.text())
        }.sorted { $0.0 < $1.0 }
    }

    public var actionTimerClock: ((LoomTimerKind, Double, @escaping () -> Void) -> (() -> Void)?)?

    @_spi(LoomTools) public var developerTimerClock: ((LoomTimerKind, Double, @escaping () -> Void) -> (() -> Void)?)? { get { actionTimerClock } set { actionTimerClock = newValue } }

    @_spi(LoomTools) public var developerAwaitClock: ((Double, @escaping () -> Void) -> (() -> Void)?)?

    public func suspendSources() { if sourcesStarted { stopSources(suspending: true) } }

    package func pauseFrames(for seconds: Double) {
        guard document.functions.contains("time.frame") else { return }
        _ = pageSession?.request([.string("pauseFrames"), .double(seconds)])
    }

    public func adopt(libraries new: LoomLibraries?) {
        guard new !== libraries else { return }
        guard let new, let current = libraries, !document.functions.isEmpty else { libraries = new; return }
        let hasAsync = document.hasAsyncActions
        let a = current.resolve(document, trust: trust), b = new.resolve(document, trust: trust)
        let same = current.documentScope === new.documentScope && a.pure.map { $0 != nil } == b.pure.map { $0 != nil } && a.actions.map { $0 != nil } == b.actions.map { $0 != nil } && a.sources.map { $0 != nil } == b.sources.map { $0 != nil } && (!hasAsync || (a.asyncActions.map { $0 != nil } == b.asyncActions.map { $0 != nil } && a.asyncAllowed == b.asyncAllowed))
        if !same { libraries = new }
    }

    package private(set) var layoutRevision = 1
    public func invalidateAllLayout() {
        layoutRevision &+= 1
        root.invalidateSubtreeLayout()
        root.forEachInSubtree { e in
            e.textLayout = nil
            if e.isLazy { e.offsetsValid = false }
        }
        pending.needsLayout = true
    }

    func invalidate(where isOutdated: (Element) -> Bool) -> Bool {
        var index = 0, stale: [Value] = []
        root.forEachInSubtree { element in
            if isOutdated(element) {
                if element.kind == .text { stale.append(.int(index)) }
                element.textLayout = nil
                element.dirty.formUnion([.paint, .layout])
                pending.needsLayout = true
            }
            if element.kind == .text { index += 1 }
        }
        return pageSession?.handle?.observe([.string("staleText"), .list(stale)])?.firstFlag != false
    }

    public func refreshEnvironment() {
        pageSession?.send([.int(10)] + (askedCurve?.event ?? []))
        needsTree = true
        pending.needsLayout = true
        delegate?.loomRuntimeNeedsFlush(self)
    }

    private func resolveHost(replacingScope: Bool = false) {
        guard !document.functions.isEmpty else { return }
        let count = document.functions.count
        let emptyActions = [(([Value], LoomCall) -> Void)?](repeating: nil, count: count)
        var bindings = libraries?.resolve(document, trust: trust) ?? (pure: .init(repeating: nil, count: count), actions: emptyActions, asyncActions: emptyActions, asyncAllowed: .init(repeating: false, count: count), sources: .init(repeating: nil, count: count))
        #if DEBUG
        if let libraries { bindings = libraries.fillingStubs(bindings, document: document, trust: trust) }
        #endif
        for (index, name) in document.functions.enumerated() where bindings.pure[index] != nil {
            if let query = LoomStandardLibrary.environmentQueries[name] {
                bindings.pure[index] = { [weak self] args in query(args, self?.environment) }
            } else if let query = LoomStandardLibrary.scopedPluginQueries[name] {
                bindings.pure[index] = { [weak self] args in query(args, self?.delegate) }
            }
            guard name == "text.measure" || name == "text.size" || name == "text.drawingSize" else { continue }
            let asksEnvironment = LoomStandardLibrary.environmentQueries[name] == nil
            guard let fallback = bindings.pure[index], spanTextLayout != nil || asksEnvironment else { continue }
            bindings.pure[index] = { [weak self, given = spanTextLayout] args in
                let layout = given ?? (asksEnvironment ? self?.environment as? LoomSpanTextLayout : nil)
                return layout.flatMap { LoomTextMeasure.hostMeasurement(name, args, layout: $0) } ?? fallback(args)
            }
        }
        #if DEBUG || LOOM_DIAGNOSTICS
        var resolved = bindings
        if let diagnostics, diagnostics.onEntry != nil {
            let names = document.functions
            for i in names.indices {
                if let body = resolved.pure[i] { resolved.pure[i] = observedPure(body, name: names[i], diagnostics: diagnostics) }
                if let body = resolved.actions[i] { resolved.actions[i] = observedAction(body, name: names[i], diagnostics: diagnostics) }
                if let body = resolved.sources[i] { resolved.sources[i] = observedSource(body, name: names[i], diagnostics: diagnostics) }
            }
        }
        #else
        let resolved = bindings
        #endif
        self.bindings = resolved
        if handle != nil {
            if replacingScope, let scope = documentScope, libraries?.documentScope !== scope { scope.detach(self) }
            let scope = replacingScope ? libraries?.documentScope?.handle : nil
            let scopeArgument: [Value] = replacingScope ? [scope.map { .int(Int(truncatingIfNeeded: $0.id)) } ?? .null] : []
            _ = withExtendedLifetime(scope) { request([.string("bindings"), Self.bindings(document, trust, libraries)] + scopeArgument) }
        }
        if sourcesStarted { pageSession?.activateSources() }
    }
    public package(set) var stats = Stats()
    public private(set) var liveElements = 0
    public private(set) var hoverHandlers = false, scrubHandlers = false, pressHandlers = false, pinchHandlers = false, scrollHandlers = false, lookHandlers = false
    public package(set) var dropTargets = false

    public struct Stats {
        public var elements = 0, evaluations = 0, flushes = 0, rowUpdates = 0, treeReads = 0, fontTables = 0
    }

    private var rustCurve: LoomCurve?
    public weak var replacement: LoomRustSession? { didSet { if replacement != nil { retire() } } }

    package var onPageRetired: (() -> Void)?
    package var onPagePresentation: ((Bool) -> Void)?
    package private(set) var answering = false

    package func retire() {
        guard !pageRefused else { return }
        pageRefused = true
        onPageRetired?()
        stopPageRows()
        schedule(.infinity)
        cancelScheduledActions()
        timers = nil
        stopSources(suspending: false, restart: sourcesStarted)
        suspended.removeAll()
        cancelPendingAwaits()
        if opening == .direct { handle = nil }
    }

    public func cancelScheduledActions() { release([.string("cancel")]); timers?.cancelAll() }

    private var successor: LoomRustSession? {
        var next = replacement
        while let later = next?.replacement { next = later }
        return next
    }

    public var lazyAllowed = true
    public var rowHeightHint: ((_ list: Element, _ item: Value) -> CGFloat?)? {
        didSet { if oldValue != nil && rowHeightHint == nil { pending.needsLayout = true } }
    }
    private var lazyRowResources: LazyRowResources?
    public private(set) var lazyForEaches: [Element] = []
    public private(set) var lazyListGeneration = 0
    package var hasLazyRowResources: Bool { lazyRowResources?.isActive == true }
    package func hasLazyRowResources(for list: Element) -> Bool { lazyRowResources?.bindings[ObjectIdentifier(list)] != nil }
    package var hasPendingLazyRowRemovals: Bool { lazyRowResources?.awaitsRetirement == true }
    package var pageResourceLists: [Int32]? {
        guard let resources = lazyRowResources else { return [] }
        if !resources.pageLists.isEmpty { return Array(resources.pageLists.keys) }
        let bound = lazyForEaches.filter { resources.bindings[ObjectIdentifier($0)] != nil }
        let nodes = bound.map(\.node)
        let wanted = Set(nodes)
        return wanted.count == resources.bindings.count && lazyForEaches.lazy.filter { wanted.contains($0.node) }.count == wanted.count ? nodes : nil
    }
    package func preparePageRow(_ id: UInt64, node: Int32, key: Value, item: Value) -> Bool {
        guard let resources = lazyRowResources, !resources.preparing,
              let binding = resources.pageLists[node] ?? lazyForEaches.first(where: { $0.node == node }).flatMap({ resources.bindings[ObjectIdentifier($0)] }) else { return false }
        resources.prepare(id, binding: binding, key: key, item: item)
        return true
    }
    package func releasePageRows() {
        guard let resources = lazyRowResources, !resources.pageRows.isEmpty else { return }
        resources.recycled.append(contentsOf: resources.pageRows.values)
        resources.pageRows.removeAll()
    }
    package func releasePageRow(_ id: UInt64) {
        guard let resources = lazyRowResources, let lease = resources.pageRows.removeValue(forKey: id) else { return }
        resources.recycled.append(lease)
    }

    package var isPreparingLazyRowResource: Bool { lazyRowResources?.preparing == true }

    package func bindLazyRowResources(to list: Element, prepare: @escaping (LoomLazyRowLifetime, Value) -> Void,
                                      retire: @escaping (LoomLazyRowLifetime) -> Void) -> Bool {
        precondition(Thread.isMainThread)
        guard !isPreparingLazyRowResource, trust == .app, lazyAllowed, list.isLazy, list.children.isEmpty,
              lazyForEaches.contains(where: { $0 === list }) else { return false }
        guard document.node(list.node, is: LOOM_NODE_ROW_KEY_IS_LOCAL) else { return false }
        let resources = lazyRowResources ?? LazyRowResources()
        let id = ObjectIdentifier(list)
        guard resources.bindings[id] == nil else { return false }
        resources.bindings[id] = LazyRowResources.Binding(prepare: prepare, retire: retire)
        lazyRowResources = resources
        guard let nodes = pageResourceLists, leasePageRows(nodes) else {
            resources.bindings[id] = nil
            return false
        }
        return true
    }

    package func bindPageRows(prepare: @escaping (LoomLazyRowLifetime, Value) -> Void, retire: @escaping (LoomLazyRowLifetime) -> Void) -> Bool {
        precondition(Thread.isMainThread)
        guard opening == .direct, trust == .app, lazyRowResources == nil, case let .list(lists) = value([.string("rowLists")]), lists.count == 1,
              let node = lists[0].asInt.flatMap(Int32.init(exactly:)), document.node(node, is: LOOM_NODE_ROW_KEY_IS_LOCAL) else { return false }
        let resources = LazyRowResources()
        resources.pageLists[node] = .init(prepare: prepare, retire: retire)
        lazyRowResources = resources
        if leasePageRows([node]) { return true }
        lazyRowResources = nil
        return false
    }

    package func tracksLazyRowRemoval(_ root: Element) -> Bool { lazyRowResources?.removals[ObjectIdentifier(root)] != nil }

    @discardableResult
    package func mergeLazyRowRemovals(into removed: inout [Element]) -> Bool {
        guard let resources = lazyRowResources, !resources.removals.isEmpty else { return false }
        let count = removed.count
        let present = Set(removed.map { ObjectIdentifier($0) })
        for (id, removal) in resources.removals where !present.contains(id) { removed.append(removal) }
        return removed.count != count
    }

    package func finishLazyRowRemovals(_ removed: [Element]) {
        guard let resources = lazyRowResources, resources.awaitsRetirement else { return }
        precondition(Thread.isMainThread)
        let retiring = resources.takeRetiring(removed)
        guard !retiring.isEmpty else { return }
        resources.retiringBatches += 1
        defer {
            resources.retiringBatches -= 1
            if lazyRowResources === resources, !resources.isActive { lazyRowResources = nil }
        }
        for lease in retiring { lease.end() }
    }

    @discardableResult
    package func endLazyRowResources(detach: (Element) -> Void) -> Bool {
        guard let resources = lazyRowResources, resources.isActive, !resources.preparing else { return false }
        precondition(Thread.isMainThread)
        lazyRowResources = nil
        detach(root)
        for removal in resources.removals.values { detach(removal) }
        for lease in resources.takeRetiring(Array(resources.removals.values)) { lease.end() }
        for lease in resources.pageRows.values { lease.end() }
        return true
    }

    private var pending = UpdateResult()
    private var unusedElements: [Int32: [Element]] = [:]

    private func takeStorage(_ node: Int, kind: NodeKind) -> Element? {
        let index = Int32(node)
        if lazyForEaches.contains(where: { $0.node == index }), kind == .group, pending.removed.last?.node == index, pending.removed.last?.kind == kind,
           var row = pending.removed.popLast() {
            if isKnownUniquelyReferenced(&row), row.canReleaseStorage {
                row.releaseStorage(into: &unusedElements)
            } else {
                pending.removed.append(row)
            }
        }
        guard unusedElements[index]?.last?.kind == kind else { return nil }
        return unusedElements[index]?.popLast()
    }
    public var willChange: ((Element) -> Void)?
    private var pendingAnimation: Double = 0
    private var pendingAnimationCurve: LoomCurve?
    let maximumElements: Int
    var permitsPageSession: Bool { trust == .app || exceeded == nil }
    private func resetSlotLimits() {
        var remaining = LoomRuntimeLimits.stateBytes
        for i in openingSlots.indices {
            guard let size = LoomRuntimeLimits.externalSize(openingSlots[i], byteLimit: remaining) else {
                openingSlots[i] = .null
                exceeded = "state memory limit"
                continue
            }
            remaining -= size
        }
    }

    public func value(of name: String) -> Value? { document.slot(named: name).map(slotValue) }
    public func listCount(of name: String) -> Int? { document.slot(named: name).flatMap { listCount($0) } }

    public func set(_ name: String, _ value: Value) { if let s = document.slot(named: name) { set(slot: s, value) } }

    public func set(_ name: String, _ value: Value, animation: Double) {
        guard let s = document.slot(named: name) else { return }
        let requested = pendingAnimation
        if animation > 0 { pendingAnimation = max(requested, animation) }
        if !set(slot: s, value) { pendingAnimation = requested }
    }

    public func animateNextFlush(_ duration: Double, curve: LoomCurve? = nil) {
        guard duration.isFinite, duration > 0 else { return }
        pendingAnimation = max(pendingAnimation, duration)
        if let curve { pendingAnimationCurve = curve }
    }

    public func publish(_ name: String, _ value: Value) { if let s = document.slot(named: name) { publish(slot: s, value) } }

    public func publish(slot: Int, _ value: Value) {
        guard document.state.indices.contains(slot) else { return }
        let send: () -> Void = { [self] in
            if let successor { successor.set(document.state[slot].name, value) }
            else { set(slot: slot, value) }
        }
        if Thread.isMainThread { send() } else { DispatchQueue.main.async(execute: send) }
    }

    @discardableResult
    public func set(slot: Int, _ value: Value) -> Bool {
        guard !pageRefused, !isPreparingLazyRowResource, document.state.indices.contains(slot) else { return false }
        return send([.int(0), .int(slot), value] + (askedCurve?.event ?? [])).contains(slot)
    }

    @discardableResult
    public func applyListOps(_ slotName: String, _ ops: [LoomListOp]) -> Bool {
        document.slot(named: slotName).map { applyListOps(slot: $0, ops) } ?? false
    }

    package func applyListOps(slot: Int, field: String? = nil, _ ops: [LoomListOp], event: [Value]? = nil) -> Bool {
        guard !pageRefused, !isPreparingLazyRowResource, document.state.indices.contains(slot), !ops.isEmpty else { return false }
        if collectingHeights {
            for list in lazyForEaches where document.node(list.node, is: LOOM_NODE_ROWS_SIZED) {
                list.lazyState.readFacts()
            }
        }
        let moves = captureMoves(slot: slot, field: field, ops)
        guard send((event ?? Self.listEvent(slot, field, ops)) + (askedCurve?.event ?? [])).contains(slot) else { return false }
        pending.lazyRowMoves += moves
        return true
    }

    private func captureMoves(slot: Int, field: String?, _ ops: [LoomListOp]) -> [LoomLazyRowMove] {
        guard !usesPlatformNodes, !lazyForEaches.isEmpty, ops.contains(where: { if case .move = $0 { return true }; return false }),
              var lists = handle?.observe([.string("boundLists"), .int(slot), field.map(Value.string) ?? .null]) else { return [] }
        var moves: [LoomLazyRowMove] = []
        while let id = lists.integer(8), let list = instances[id] {
            for case let .move(key, _, from) in ops {
                guard let i = lazyIndex(of: key, in: list, hint: from), let rows = list.lazyRows, rows.indices.contains(i) else { continue }
                let offset = list.rowOffsets.indices.contains(i) ? list.rowOffsets[i] : 0
                moves.append(LoomLazyRowMove(list: list, key: key, row: rows[i], oldOffset: offset, oldIndex: i))
            }
        }
        return moves
    }

    private lazy var handlerNames = Set(document.handlers.map(\.name))

    package var eventPassed = false
    public func hasHandler(_ name: String) -> Bool { handlerNames.contains(name) }

    @discardableResult
    public func handle(_ name: String, _ arguments: [Value] = [], directInput: Bool = false) -> Bool {
        guard !pageRefused, !isPreparingLazyRowResource, let h = document.handlers.first(where: { $0.name == name }) else { return false }
        #if DEBUG || LOOM_DIAGNOSTICS
        observeEvent(name, arguments, handled: true)
        #endif
        perform(action: h.action, on: nil, arguments: h.arguments(arguments), directInput: directInput)
        return true
    }

    public var isHandlingDirectInput: Bool { !isDirectInputSuppressed && pageSession?.directInput == true }
    public private(set) var userActions: UInt64 = 0
    public private(set) var userActionUptime: Double = 0
    private var directInputSuppressed = 0
    package var isDirectInputSuppressed: Bool { directInputSuppressed > 0 }

    package func beginSuppressingDirectInput() { directInputSuppressed += 1 }
    package func endSuppressingDirectInput() { directInputSuppressed -= 1 }

    package func withoutDirectInput<T>(_ body: () throws -> T) rethrows -> T {
        guard trust != .app else { return try body() }
        beginSuppressingDirectInput()
        defer { endSuppressingDirectInput() }
        return try body()
    }

    func countUserAction() {
        guard directInputSuppressed == 0 else { return }
        userActions &+= 1
        userActionUptime = ProcessInfo.processInfo.systemUptime
    }

    func refreshUserActionUptime() {
        guard directInputSuppressed == 0 else { return }
        userActionUptime = ProcessInfo.processInfo.systemUptime
    }

    public func perform(action: Int32, on element: Element?, arguments: [Value] = [], directInput: Bool = false) {
        guard !pageRefused, !isPreparingLazyRowResource, (0..<document.nodeFacts.actions).contains(Int(action)) else { return }
        #if DEBUG || LOOM_DIAGNOSTICS
        if let debugger = diagnostics?.actionDebugger {
            guard debugger.pausedAction == nil else { return }
            let hasElement = element != nil
            if debugger.intercept(action, resume: { [weak self, weak element] in
                guard !hasElement || element != nil else { return }
                self?.dispatchAction(action, on: element, locals: element?.actionLocals(action, arguments) ?? arguments)
            }) { return }
        }
        #endif
        let direct = directInput && directInputSuppressed == 0
        traceInput?("input", String(action), [.string(element?.style.id ?? "")] + arguments)
        if direct { countUserAction() }
        dispatchAction(action, on: element, locals: element?.actionLocals(action, arguments) ?? arguments, directInput: direct)
    }

    private func dispatchAction(_ action: Int32, on element: Element?, locals: [Value], directInput: Bool = false) {
        guard let pageSession = pageSession else { lastActionError = "unable to open page"; return }
        var owner = ""
        if let element, document.nodeFacts.exclusive.contains(Int(action)) {
            let link = element.link
            if link.actionID == nil { lastActionID += 1; link.actionID = lastActionID }
            owner = String(link.actionID ?? 0)
        }
        lastActionError = nil
        pageSession.send([.int(9), .int(Int(action)), .list(locals), .string(owner)] + (directInput ? [.bool(true)] : []) + (askedCurve?.event ?? []))
        if let error = pageSession.actionError { lastActionError = error }
    }

    public func writeBinding(_ element: Element, _ value: Value, newValue: Value? = nil) {
        guard let slot = element.storedStyle.binding else { return }
        set(slot: Int(slot), value)
        if let a = element.storedStyle.onChange { perform(action: a, on: element, arguments: [newValue ?? value]) }
    }

    @discardableResult
    public func writeToggle(_ element: Element, to on: Bool, allowsChange: Bool = true, directInput: Bool = false) -> Bool {
        guard element.kind == .toggle, !element.storedStyle.disabled else { return true }
        if element.storedStyle.binding != nil { writeBinding(element, .bool(on)); return true }
        guard allowsChange, let a = element.storedStyle.onChange else { return true }
        perform(action: a, on: element, arguments: [.bool(on)], directInput: directInput)
        return false
    }

    @discardableResult
    public func openLink(_ target: String, from element: Element, directInput: Bool = false) -> Bool {
        var current: Element? = element
        while let node = current {
            if let action = node.style.onLink {
                perform(action: action, on: node, arguments: [.string(target)], directInput: directInput)
                return true
            }
            current = node.parent
        }
        return handle("link", [.string(target)])
    }

    package var awaitsFlush: Bool { trust < .app || pendingAnimation > 0 || hasPendingChanges }
    public var hasPendingChanges: Bool { stateChanged || pending.needsLayout || !pending.changed.isEmpty }
    package func takeRustCurve() -> LoomCurve? { defer { rustCurve = nil }; return rustCurve }
    private var askedCurve: LoomCurve? {
        guard pendingAnimation > 0 else { return nil }
        var curve = LoomUpdateChange.curve(pendingAnimationCurve, duration: pendingAnimation)
        curve.duration = pendingAnimation
        return curve
    }

    func takeAnimation() -> (duration: Double, curve: LoomCurve?) {
        defer { (pendingAnimation, pendingAnimationCurve) = (0, nil) }
        guard let curve = askedCurve else { return (0, nil) }
        if pageSession != nil, curve.duration > rustCurve?.duration ?? 0 { rustCurve = curve }
        return (curve.duration, pendingAnimationCurve == nil ? nil : curve)
    }

    public func protectFromCapture(_ e: Element, _ isProtected: Bool) {
        guard e.storedStyle.preventsCapture != isProtected else { return }
        if let id = instances.first(where: { $0.value === e })?.key { _ = request([.string("protectFromCapture"), .int(Int(truncatingIfNeeded: id)), .bool(isProtected)]) }
        e.storedStyle.preventsCapture = isProtected
        e.dirty.insert(.paint)
        pending.changed.append(e)
        delegate?.loomRuntimeNeedsFlush(self)
    }
    public func performMove(_ e: Element, from: Int, to: Int) {
        guard !isPreparingLazyRowResource, e.kind == .forEach, let a = e.storedStyle.onMove, Int(a) < document.nodeFacts.actions else { return }
        dispatchAction(a, on: e, locals: e.locals + [.int(from), .int(to)])
    }

    private var hasWatches = false
    private var projectsChanges = false
    private var collectingHeights = false

    fileprivate func flushWatches() {
        if projectsChanges, stateChanged || page != nil && dirty { _ = accept([.string("projectChanges"), .list([])]) }
    }

    private var stateChanged = false
    private var treeRevision: UInt64?
    private var pendingRowRanges: [Int: UInt64] = [:]
    private var instances: [UInt64: Element] = [:]
    package func projectedElement(instance id: UInt64) -> Element? { instances[id] }
    package func projectedInstance(of element: Element) -> UInt64? { instances.first { $0.value === element }?.key }
    package private(set) var projectedMedia: [Element] = []
    package var answersWindow: (([UInt8]) -> [UInt8]?)?
    package var submitsSecret: ((String, String) -> Void)?
    private var needsTree = false
    package private(set) var usesPlatformNodes = false
    package private(set) var hasDeferredRust = false
    package var hasPendingTreeChanges: Bool { pending.needsLayout || !pending.changed.isEmpty }

    package func deferFlushForRust() {
        _ = takeAnimation()
        if stateChanged || needsTree { hasDeferredRust = true }
        needsTree = false
        stateChanged = false
    }

    package func restoreDeferredFlush() {
        if hasDeferredRust { readElements() }
    }

    public func rowKeys(_ list: Element) -> [Value] {
        guard let id = list.scrollInstance else { return [] }
        var reply = handle?.observe([.string("listKeys"), .int(Int(truncatingIfNeeded: id))])
        return reply?.values() ?? []
    }

    public func rowKey(of row: Element) -> Value? { row.parent?.isLazy == true ? row.key : nil }

    public func lazyIndex(of key: Value, in list: Element, hint: Int? = nil) -> Int? {
        if trust < .app {
            let keys = rowKeys(list)
            if let hint, keys.indices.contains(hint), keys[hint] == key { return hint }
            return keys.firstIndex(of: key)
        }
        guard let id = list.scrollInstance else { return nil }
        var reply = handle?.observe([.string("listIndex"), .int(Int(truncatingIfNeeded: id)), key, hint.flatMap(UInt32.init(exactly:)).map { .int(Int($0)) } ?? .null])
        return reply?.count()
    }

    public func realizeRow(withId name: String, in only: Element? = nil) -> Element? {
        guard !isPreparingLazyRowResource else { return nil }
        let lists = only.map { scope in
            scope.isLazy ? [scope] : lazyForEaches.filter { sequence(first: $0, next: { $0.parent }).contains { $0 === scope } }
        } ?? lazyForEaches
        for inactive in [false, true] {
            for list in lists where list.rowCount > 0 && list.isInactiveAlternative == inactive {
                guard let id = list.scrollInstance else { continue }
                var reply = handle?.observe([.string("listRow"), .int(Int(truncatingIfNeeded: id)), .string(name)])
                if let count = reply?.integer(8) { stats.evaluations = Int(clamping: count) }
                if let index = reply?.count(), !list.isLazyRowRealized(index), let row = realize(list, row: index) { return row }
            }
        }
        return nil
    }

    func show(_ list: Element, _ indices: [Int]? = nil) {
        guard !isPreparingLazyRowResource else { return }
        let node = Value.int(Int(list.node))
        let rows: Value = indices.map { .list([node, .list($0.map(Value.int))]) } ?? .list([node, .int(0), .int(list.rowCount)])
        if let id = list.scrollInstance, accept([.string("projectChanges"), .list([rows]), .int(Int(truncatingIfNeeded: id))]) != nil {
            projectsChanges = hasWatches
            readElements(projectingRows: true)
            retirePageRows(afterProjection: true)
        }
    }

    @discardableResult
    public func realize(_ list: Element, row i: Int) -> Element? {
        guard i >= 0, i < list.rowCount else { return nil }
        if let row = list.lazyRows?[i] { return row }
        let moved = pending.lazyRowMoves.first { $0.list === list && $0.oldIndex == i }
        let index = moved.flatMap { lazyIndex(of: $0.key, in: list) } ?? i
        var indices = list.children.compactMap { $0.locals.last?.asInt }
        if !indices.contains(index) { indices.append(index) }
        if index != i { indices.append(i) }
        show(list, indices.sorted())
        guard let rows = list.lazyRows, rows.indices.contains(index) else { return nil }
        return rows[index]
    }

    public func unrealize(_ list: Element, row i: Int) {
        guard i >= 0, i < list.rowCount, list.lazyRows?[i] != nil else { return }
        show(list, list.children.compactMap { $0.locals.last?.asInt }.filter { $0 != i })
    }

    public func moveRow(_ list: Element, from: Int, to: Int, tellsPage: Bool = true) -> Bool {
        moveRow(list, from: from, to: to, holding: false, tellsPage: tellsPage)
    }

    func moveRow(_ list: Element, from: Int, to: Int, holding: Bool, tellsPage: Bool) -> Bool {
        guard !isPreparingLazyRowResource, let id = list.scrollInstance, from != to else { return false }
        if !tellsPage { return readElements() && instances[id] === list }
        if stateChanged {
            func item(at index: Int) -> Element? {
                if let rows = list.lazyRows { return rows.indices.contains(index) ? rows[index] : nil }
                return list.children.indices.contains(index) ? list.children[index] : nil
            }
            let row = item(at: from), next = item(at: from < to ? from + 1 : from - 1)
            let count = list.rowCount
            guard readElements(), instances[id] === list else { return false }
            if let row, row.parent === list, list.reorderIndex(of: row) == to, count == list.rowCount,
               next == nil || next === item(at: from) { return true }
        }
        guard var result = handle?.observe([.string("moveDisplayRow"), .int(Int(truncatingIfNeeded: id)), .int(from), .int(to), .bool(holding)]),
              result.byte() == 1 else { return false }
        dirty = true
        guard readElements() else { return false }
        if let hint = rowHeightHint, !collectingHeights {
            collectingHeights = true
            defer { collectingHeights = false }
            if let heights = hostHeights(list, hint) { list.rowHeights = heights }
        }
        return true
    }

    @discardableResult
    func readElements(projectingRows: Bool = false, frameRevision: LoomRustReader? = nil) -> Bool {
        let hosting = runtime === self, since = hosting ? treeRevision : nil
        var request: [Value] = [.string(hosting ? "hostElements" : "elements"), since.map { .int(Int(truncatingIfNeeded: $0)) } ?? .null]
        if hosting, !pendingRowRanges.isEmpty { request.append(.list(pendingRowRanges.keys.map { .int($0) })) }
        if frameRevision == nil { stats.treeReads &+= 1 }
        guard var reader = frameRevision ?? handle?.observe(request),
              let evaluations = reader.integer(8), let updates = reader.integer(8), let revision = reader.integer(8) else { return false }
        if frameRevision != nil, revision != since || !pendingRowRanges.isEmpty { return readElements(projectingRows: projectingRows) }
        (stats.evaluations, stats.rowUpdates) = (Int(clamping: evaluations), Int(clamping: updates))
        if revision == since {
            while !reader.isAtEnd {
                guard let index = reader.count(), let id = pendingRowRanges[index],
                      let runs = reader.items(minimum: 16, RowMoves.read) else { return false }
                instances[id]?.lazyState.rowMoves = runs
                pendingRowRanges.removeValue(forKey: index)
            }
            needsTree = false
            hasDeferredRust = false
            return true
        }
        var previous: [UInt64: UInt64] = [:]
        var moves: [UInt64: [RowMoves]] = [:]
        var missingRowRanges: [Int: UInt64] = [:]
        guard let update = reader.byte(),
              let ids: [(UInt64, Int, Value, UInt8)] = reader.items(minimum: 13, { cursor in
                  guard let id = cursor.integer(8), let rows = cursor.count(), let flags = cursor.byte() else { return nil }
                  if flags & 16 != 0 {
                      guard let origin = cursor.integer(8) else { return nil }
                      previous[id] = origin
                  }
                  guard let key = flags & 1 == 0 ? Value.null : cursor.value() else { return nil }
                  if flags & 32 != 0 {
                      guard let runs = cursor.items(minimum: 16, RowMoves.read) else { return nil }
                      moves[id] = runs
                  }
                  return (id, rows, key, flags)
              }) else { return false }
        guard let pointers = hosting ? reader.byte() : 0, pointers <= 31 else { return false }
        let structural = update == 1, layout = update != 2
        var changed: [Element] = []
        let old = instances
        let prior = ids.map { old[previous[$0.0] ?? $0.0] }
        if hosting, pendingAnimation > 0, let willChange {
            for (info, element) in zip(ids, prior) where info.3 & 2 != 0 {
                if let element { willChange(element) }
            }
        }
        var removed: [Element] = []
        if structural, !old.isEmpty {
            let retained = Set(ids.map { previous[$0.0] ?? $0.0 })
            let gone = old.compactMap { retained.contains($0.key) ? nil : $0.value }
            let retired = Set(gone.map(ObjectIdentifier.init))
            for item in gone {
                if let parent = item.parent, retired.contains(ObjectIdentifier(parent)) { continue }
                removed.append(item)
            }
        }
        var measured: [ObjectIdentifier: CGFloat] = [:]
        if structural && !projectingRows {
            for list in lazyForEaches where !list.lazyState.rowHeights.isEmpty {
                for row in list.children {
                    if let i = row.locals.last?.asInt, list.lazyState.rowHeights.indices.contains(i) {
                        measured[ObjectIdentifier(row)] = list.lazyState.rowHeights[i]
                    }
                }
            }
        }
        var current: [UInt64: Element] = [:], lists: [Element] = [], media: [Element] = []
        var index = 0
        var recycled = false
        let recycle: ((Int, NodeKind) -> Element?)? = projectingRows && pendingAnimation == 0 ? { [self] node, kind in
            let element = takeStorage(node, kind: kind)
            recycled = element != nil
            return element
        } : nil
        guard let tree = reader.readTree(document, reusing: prior, includesFrames: !hosting, keepingChildren: !structural, recycling: recycle, visit: { element in
            guard ids.indices.contains(index) else { return }
            let (id, rows, key, flags) = ids[index]
            if element !== prior[index], !recycled { self.stats.elements &+= 1 }
            recycled = false
            if element.kind == .forEach {
                element.lazyState.rowMoves = moves[id]
                if hosting, moves[id] == nil, element.storedStyle.onMove != nil { missingRowRanges[index] = id }
            }
            if structural && element.kind == .media { media.append(element) }
            if hosting {
                if flags & 2 != 0 {
                    if !projectingRows, prior[index] != nil, self.pending.changed.isEmpty { element.dirty.subtract([.created, .inserted]) }
                    if structural { element.invalidateLayout() }
                    else {
                        if layout {
                            element.awaitsMeasure = true
                            element.needsLayout = true
                            element.subtreeNeedsLayout = true
                            sequence(first: element, next: { $0.parent }).first { $0.parent?.isLazy == true }?.subtreeNeedsLayout = true
                        }
                    }
                    let fresh = prior[index] == nil
                    let report = fresh ? element.parent?.isLazy != true : !structural || element.dirty.isSubset(of: .moved)
                    element.dirty.formUnion(structural && !fresh ? [.paint, .layout, .children] : layout ? [.paint, .layout] : [.paint])
                    if report { changed.append(element) }
                }
            }
            element.key = key
            if element.kind == .forEach || element.kind.isScroll { element.scrollInstance = id }
            current[id] = element
            if rows != UInt32.max {
                if element.isLazy {
                    element.lazyRows?.removeAll(keepingCapacity: true)
                    element.lazyRows?.append(contentsOf: repeatElement(nil, count: rows))
                } else {
                    element.lazyRows = Array(repeating: nil, count: rows)
                }
                if !element.lazyState.rowHeights.isEmpty, element.lazyState.rowHeights.count != rows {
                    element.lazyState.rowHeights.removeAll(keepingCapacity: true)
                    element.lazyState.rowHeights.append(contentsOf: repeatElement(0, count: rows))
                }
                element.lazyState.factsPage = self
                lists.append(element)
            }
            index += 1
        }), index == ids.count else { return false }
        for item in removed {
            if owner != nil { lazyRowResources?.detach(item) }
            item.parent = nil
        }
        if hosting {
            pointerCensus = PointerCensus(rawValue: pointers)
            if hasBusy { busyGeneration &+= 1 }
            if structural {
                hierarchyGeneration &+= 1
            }
            scrollTargetGeneration &+= 1
            if root != nil {
                if structural {
                    pending.removed += removed
                    for entry in ids where old[previous[entry.0] ?? entry.0] == nil {
                        guard let row = current[entry.0], let parent = row.parent, parent.isLazy else { continue }
                        if entry.3 & 8 != 0 || !projectingRows && parent.scrollInstance.flatMap({ old[$0] }) != nil { row.dirty.insert(.inserted) }
                    }
                    pending.changesChildren = true
                }
                if pending.changed.isEmpty { pending.changed = changed }
                else {
                    let noted = Set(pending.changed.map(ObjectIdentifier.init))
                    pending.changed += changed.filter { !noted.contains(ObjectIdentifier($0)) }
                }
                pending.needsLayout = pending.needsLayout || layout && (structural || !changed.isEmpty)
            }
        }
        if structural { projectedMedia = media }
        (treeRevision, hasDeferredRust, usesPlatformNodes) = (revision, false, false)
        pendingRowRanges = missingRowRanges
        (root, instances, liveElements) = (tree, current, current.count)
        if lists.count > 1 { lists.sort { ($0.scrollInstance ?? 0) < ($1.scrollInstance ?? 0) } }
        if !lazyForEaches.elementsEqual(lists, by: { $0 === $1 }) { lazyListGeneration &+= 1 }
        lazyForEaches = lists
        for list in lists {
            if layout, !projectingRows, list.isLazyGrid, let id = list.scrollInstance, old[id] != nil,
               let scroll = sequence(first: list, next: { $0.layoutParent }).first(where: { $0.kind.isScroll }) {
                _ = handle?.observe([.string("gridEdit"), .int(Int(truncatingIfNeeded: id)), .double(scroll.scrollOffset.y)])
            }
            for child in list.children {
                guard let i = child.locals.last?.asInt, list.lazyRows?.indices.contains(i) == true else { continue }
                list.lazyRows?[i] = child
                if !measured.isEmpty, let height = measured[ObjectIdentifier(child)], list.lazyState.rowHeights.indices.contains(i) {
                    list.lazyState.rowHeights[i] = height
                }
            }
        }
        needsTree = false
        return true
    }

    @discardableResult
    public func flush() -> UpdateResult {
        guard !isPreparingLazyRowResource else { return UpdateResult() }
        stats.flushes &+= 1
        flushWatches()
        if stateChanged || needsTree {
            stateChanged = false
            readElements()
            if let hint = rowHeightHint, !collectingHeights {
                collectingHeights = true
                defer { collectingHeights = false }
                for list in lazyForEaches {
                    guard let heights = hostHeights(list, hint) else { continue }
                    if !list.lazyState.rowHeights.elementsEqual(heights, by: { $0.bitPattern == $1.bitPattern }) {
                        pending.needsLayout = true
                        list.rowHeights = heights
                    }
                }
            }
        }
        var result = UpdateResult()
        swap(&result, &pending)
        unusedElements.removeAll(keepingCapacity: true)
        (result.animation, result.animationCurve) = takeAnimation()
        return result
    }

    package var stepFollower: LoomStepFollower?
    private struct Host { weak var session: LoomRustSession? }
    private static var hosts: [UInt64: Host] = [:], next: UInt64 = 0
    private static let lock = NSRecursiveLock()
    package static var owners: [AnyObject] { lock.withLock { hosts.values.compactMap { $0.session.flatMap { $0.owner as AnyObject? ?? $0.delegate as AnyObject? } } } }
    private let id: UInt64
    private var runtime: LoomRustSession? { opening == .borrowed ? nil : self }
    private(set) var directInput = false
    private var countedPress = false
    private struct PageCallKey: Hashable { let request: UInt64, branch: Int }
    private var pageCalls: [PageCallKey: LoomCallToken] = [:]
    private typealias Subscription = (id: UInt64, args: [Value], cancel: (() -> Void)?)
    private var subscriptions: [Subscription?] = []
    private var suspended: [[Value]] = []
    private var generation = 0
    private var page: LoomTestPage? { rule as? LoomTestPage }
    private var currentBindings: LoomLibraries.Bindings? { runtime?.bindings ?? page?.bindings }
    private var origin: AnyObject? { (runtime?.delegate as AnyObject?) ?? page?.origin }
    private var timerClock: ((LoomTimerKind, Double, @escaping () -> Void) -> (() -> Void)?)? { runtime?.actionTimerClock ?? page?.actionTimerClock }
    private lazy var sleeps = document.functions.contains("time.sleep")
    private lazy var readsWall = document.functions.contains("time.now")
    private(set) var clockNotice: LoomAlignedClock?
    private(set) var wallTimer: DispatchSourceTimer?
    private var wallClocks = 0 {
        didSet {
            clockNotice = wallClocks == 0 ? nil : clockNotice ?? LoomAlignedClock { [weak self] in _ = self?.send([.int(13)]) }
            followWall()
        }
    }
    private(set) var wallAhead = Double.nan
    private func moment() -> Value {
        guard readsWall else { return .double(clock) }
        let fixed = LoomStandardLibrary.wallTime?()
        let wall = fixed ?? Date().timeIntervalSince1970
        if abs(wall - clock - wallAhead) < (fixed == nil ? 0.01 : 1e-6) {
            return .double(clock)
        }
        wallAhead = wall - clock
        return .list([.double(clock), .double(wall)])
    }
    private var sleepingCalls: Int {
        guard sleeps, var reply = request([.string("sleeping")]) else { return 0 }
        return reply.count() ?? 0
    }
    public var pendingAwaitCount: Int { pageCalls.count + sleepingCalls }
    public var activeSubscriptions: Int { subscriptions.indices.reduce(0) { $0 + (subscriptions[$1]?.cancel != nil || runsInRust(document.sources[$1]) ? 1 : 0) } }
    private func runsInRust(_ source: Source) -> Bool { currentBindings?.sources[Int(source.function)] == nil && LoomLibraries.clock(document.functions[Int(source.function)]) != nil }
    private var awaitingReply = false
    package weak var text: TextMeasurer?
    var measuring: [Element]?
    private var projection: (environment: LoomFindEnvironment, text: TextMeasurer?)?
    package var onRendered: (() -> Void)?
    package func searchRows(_ request: [Value], environment: LoomFindEnvironment, text: TextMeasurer?) -> LoomRustReader? {
        guard projection == nil else { return nil }
        projection = (environment, text)
        defer { projection = nil }
        return handle?.observe(request)
    }
    private let thread = ObjectIdentifier(Thread.current)
    private weak var rule: LoomRules?
    package weak var owner: LoomRustSessionHost?
    package var gradientSpaces: (revision: (Int, Int), color: (String) -> ((CGFloat) -> LoomColor)?)?
    package private(set) var handle: LoomBridgeObject?
    package func setStructuralAnimation(_ seconds: Double) { _ = handle?.observe([.string("structuralAnimation"), .double(seconds)]) }
    package func movedByReveal(_ scroll: Element) -> Bool {
        var reply = scroll.scrollInstance.flatMap { handle?.observe([.string("movedByReveal"), .int(Int(truncatingIfNeeded: $0))]) }
        return reply?.byte() == 1
    }
    package func keepOffset(of scroll: Element) { _ = scroll.scrollInstance.map { handle?.observe([.string("keepOffset"), .int(Int(truncatingIfNeeded: $0))]) } }
    private var cancelWake: (() -> Void)?
    package private(set) var due = Double.infinity
    package private(set) var clock = 0.0
    private var elapsed: Double { runtime?.keepsTimers == true ? ProcessInfo.processInfo.systemUptime : windowClock?.elapsed() ?? ProcessInfo.processInfo.systemUptime }
    package var windowClock: (now: () -> Double, media: () -> Double, elapsed: () -> Double)?
    package weak var scrollReplies: LoomScrollReplies?
    private var timers: LoomActionTimers?
    var actionError: String? {
        switch failure as? LoomPageFailure {
        case .timerLimit: return "timer limit"
        case .actionLimit: return "action instruction limit"
        case .expressionLimit: return "expression instruction limit"
        case .arenaLimit: return "value arena"
        case .stateLimit: return "state memory limit"
        case .elementLimit: return runtime?.exceeded
        default: return nil
        }
    }
    package var dirty = true, changesFromRender = false, pendingScroll = false
    private var chunks: [UInt8] = [], chunkShapes: [LoomShape] = [], rowsAhead: LoomRowsAhead?
    package static let initialSurface: Value = .list([.int(0), .int(0), .int(0), .int(1), .int(1), .int(0), .null, .int(0)])

    func prepareLayout(_ layout: LoomHostLayout) -> Bool {
        guard thread == ObjectIdentifier(Thread.current), handle != nil, permitsPageSession else { return false }
        if owner == nil, layout.hostedSession !== self, text !== layout.measurer { text = layout.measurer; layoutRevision &+= 1 }
        giveFonts()
        if root.subtreeInvalidated {
            guard handle?.observe([.string("invalidateLayout")]) != nil else { return false }
            root.subtreeInvalidated = false
        }
        return true
    }

    private static func bindings(_ document: Document, _ trust: LoomTrust, _ libraries: LoomLibraries?) -> Value {
        .list(document.functions.flatMap { name in
            var declared = libraries?.functions(named: name) ?? []
            #if DEBUG
            if declared.isEmpty, trust == .app, let stubs = libraries?.stubs?() { declared = stubs.functions(named: name) }
            #endif
            declared.removeAll { !trust.allows($0.access) }
            let refused = declared.isEmpty && trust != .app ? LoomLibraries.clock(name) : nil
            return (refused.map { [$0] } ?? declared.filter { libraries?.isAnsweredByRust($0) != true }).map { function in
                Value.list([.string(name), .int(Int(function.kind.rawValue)), .int(Int((refused == nil ? function.access : .app).rawValue)), .int(function.arity.lowerBound), .int(function.arity.upperBound)])
            }
        })
    }

    package convenience init?(_ document: Document, _ trust: LoomTrust, _ libraries: LoomLibraries?, measurementEnvironment: LoomEnvironment? = nil, initialState: [String: Value] = [:], rule: LoomRules? = nil, text: TextMeasurer? = nil, settings: Value? = nil) {
        self.init(document: document, environment: measurementEnvironment, initialState: initialState, libraries: libraries, trust: trust, text: text, mode: .borrowed)
        self.rule = rule
        guard open(settings, initialState, scope: libraries?.documentScope?.handle) else { return nil }
        projectsChanges = hasWatches && rule is LoomTestPage && request([.string("projectChanges"), .list([])]) != nil
    }

    package enum Opening { case borrowed, hosted, platform, direct }
    private let opening: Opening
    private let drawsPins: Bool
    private let pageRules: String?

    public convenience init(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], lazy: Bool = true, libraries: LoomLibraries? = nil, trust: LoomTrust = .untrusted, maximumElements: Int = LoomRuntimeLimits.elements, spanTextLayout: LoomSpanTextLayout? = nil, imageSizes: ((String) -> CGSize?)? = nil, text: TextMeasurer? = nil, drawsPins: Bool = false, pageRules: String? = nil) {
        self.init(document: document, environment: environment, initialState: initialState, lazy: lazy, libraries: libraries, trust: trust, maximumElements: maximumElements, spanTextLayout: spanTextLayout, imageSizes: imageSizes, text: text, drawsPins: drawsPins, pageRules: pageRules, mode: .hosted)
    }

    package init(document: Document, environment: LoomEnvironment? = nil, initialState: [String: Value] = [:], lazy: Bool = true, libraries: LoomLibraries? = nil, trust: LoomTrust = .untrusted, maximumElements: Int = LoomRuntimeLimits.elements, spanTextLayout: LoomSpanTextLayout? = nil, imageSizes: ((String) -> CGSize?)? = nil, text: TextMeasurer? = nil, drawsPins: Bool = false, windowClock: (now: () -> Double, media: () -> Double, elapsed: () -> Double)? = nil, pageRules: String? = nil, mode: Opening, replacing old: LoomRustSession? = nil) {
        id = Self.lock.withLock { Self.next += 1; return Self.next }
        self.text = text
        self.maximumElements = min(max(1, maximumElements), LoomRuntimeLimits.elements)
        self.windowClock = windowClock
        self.document = document
        self.libraries = libraries
        storedTrust = trust
        self.lazyAllowed = lazy
        self.opening = mode
        self.drawsPins = drawsPins
        self.pageRules = pageRules
        self.environment = environment
        self.imageSizes = imageSizes
        self.spanTextLayout = spanTextLayout
        openingSlots = mode == .borrowed ? [] : document.state.map { initialState[$0.name] ?? $0.initial }
        suppliedSlots = Set(initialState.keys)
        guard mode != .borrowed else { return }
        if trust < .app { resetSlotLimits() }
        resolveHost()
        openHost(replacing: old?.handle)
    }

    private func adopt(_ facts: UInt32) {
        func has(_ bit: Int) -> Bool { facts & UInt32(bit) != 0 }
        (hasWatches, hasPagers, declinesFocus) = (has(LOOM_FACT_WATCHES_CHANGES), has(LOOM_FACT_PAGES), has(LOOM_FACT_DECLINES_FOCUS))
        (hasLoadMore, hasGeometryBindings) = (has(LOOM_FACT_LOADS_MORE), has(LOOM_FACT_BINDS_GEOMETRY))
        hasSwallowsScroll = has(LOOM_FACT_SWALLOWS_SCROLL)
        (hasDragThresholds, hasBusy) = (has(LOOM_FACT_HAS_DRAG_THRESHOLDS), has(LOOM_FACT_BUSY))
        (hasTransitions, hasOpacity) = (has(LOOM_FACT_HAS_TRANSITIONS), has(LOOM_FACT_HAS_OPACITY))
        guard opening != .borrowed else { return }
        (hoverHandlers, scrubHandlers, pressHandlers) = (has(LOOM_FACT_HEARS_HOVER), has(LOOM_FACT_HEARS_SCRUB), has(LOOM_FACT_HEARS_PRESS))
        (dropTargets, pinchHandlers) = (has(LOOM_FACT_TAKES_DROPS), has(LOOM_FACT_HEARS_PINCH))
        (scrollHandlers, lookHandlers) = (has(LOOM_FACT_HEARS_SCROLL), has(LOOM_FACT_HEARS_LOOK))
    }

    private static func streamedRows(_ value: Value) -> Int? {
        guard case let .list(items) = value, items.count >= 256 else { return nil }
        return items.count
    }

    private func releaseOpeningSlots() {
        let slots = openingSlots
        openingSlots = []
        guard slots.contains(where: { Self.streamedRows($0) != nil }) else { return }
        DispatchQueue.global(qos: .utility).async { withExtendedLifetime(slots) {} }
    }

    private func openHost(_ previous: LoomBridgeObject? = nil, reopening: Bool = false, isScoped: Bool = true, replacing old: LoomBridgeObject? = nil) {
        let platform = opening == .platform
        pageRefused = false
        guard permitsPageSession, open(nil, [:], scope: reopening ? previous : libraries?.documentScope?.handle, reopening: reopening, isScoped: isScoped, replacing: old) else {
            handle = nil
            pageRefused = true
            root = Element(node: document.root, kind: .spacer)
            return
        }
        projectsChanges = opening != .direct && !platform && hasWatches && request([.string("projectChanges"), .list([])]) != nil
        releaseOpeningSlots()
        if opening == .direct { return }
        treeRevision = nil
        pendingRowRanges.removeAll()
        if platform, lazyAllowed, !hasGeometryBindings, readPlatformNodes() {
            usesPlatformNodes = true
            hasDeferredRust = true
        } else if !readElements() {
            root = Element(node: document.root, kind: .spacer)
        }
        pending.needsLayout = true
    }

    private func open(_ settings: Value?, _ initialState: [String: Value], scope: LoomBridgeObject?, reopening: Bool = false, isScoped: Bool = true, replacing old: LoomBridgeObject? = nil) -> Bool {
        Self.lock.withLock { Self.hosts[id] = Host(session: self) }
        let bytes = settings != nil ? document.memoized("offscreenBytes") { [UInt8](document.withoutBehaviour().encoded()) }
            : (trust == .app ? document.bundledBytes : nil) ?? [UInt8](document.encoded())
        let settings = settings ?? Self.initialSurface
        let initial = runtime?.openingSlots.enumerated().map { slot, value -> Value in
            if let count = Self.streamedRows(value) { return .list([.int(slot), .null, .int(count)]) }
            return .list([.int(slot), value])
        } ?? initialState.compactMap { name, value in document.slot(named: name).map { .list([.int($0), value]) } }
        var mode: [Value] = [.bool(true), .string(drawsPins ? "drawsPins" : "rawInputs")]
        if text is LoomHostLinkMeasurer { mode.append(.string("drawsTexts")) }
        if let rule, !(rule is LoomTestPage) { mode.append(.string("rule")) }
        if let pageRules { mode += [.string("rules"), .string(pageRules)] }
        givenFonts = (nil, .null)
        if let fonts = newFonts() {
            givenFonts = fonts
            stats.fontTables &+= 1
            mode += [.string("fonts"), fonts.table]
        }
        if maximumElements < LoomRuntimeLimits.elements, trust < .app || opening == .direct { mode += [.string("elementLimit"), .int(maximumElements)] }
        if !lazyAllowed { mode.append(.string("eagerRows")) }
        if let id = scope.map({ Value.int(Int(truncatingIfNeeded: $0.id)) }) {
            mode += isScoped ? [.string("documentScope"), reopening ? .list([id]) : id] : [.string("swipedRows"), id]
        }
        if let old { mode += [.string("replaces"), .int(Int(truncatingIfNeeded: old.id))] }
        let config = LoomRustPacket(.list([settings, Self.bindings(document, trust, libraries), .list(initial), .record([:]), .null] + mode), compact: true)
        let answered = withExtendedLifetime((scope, old)) { loom_page_open_hosted(bytes, bytes.count, UInt32(trust.rawValue), config.bytes, config.bytes.count, id, Self.ask) }
        chunks = []; chunkShapes = []; rowsAhead = nil
        wallAhead = .nan
        if answered.refusal.length > 0 { runtime?.exceeded = (try? answered.refusal.bytes()).map { String(decoding: $0, as: UTF8.self) } }
        do { handle = try LoomBridgeObject(answered.answer) }
        catch LoomPageFailure.frameLimit { failure = LoomPageFailure.frameLimit; runtime?.exceeded = "frame instruction limit"; return false }
        catch LoomPageFailure.elementLimit { failure = LoomPageFailure.elementLimit; runtime?.exceeded = "more than \(runtime?.maximumElements ?? LoomRuntimeLimits.elements) elements"; return false }
        catch LoomPageFailure.timeLimit { failure = LoomPageFailure.timeLimit; runtime?.exceeded = "evaluation ran longer than \(LoomRuntimeLimits.evaluationSeconds) s"; return false }
        catch { failure = error; return false }
        adopt(answered.facts)
        if defaultAwaitTimeout != LoomRuntimeLimits.defaultAwaitTimeout, !setAwaitTimeout(defaultAwaitTimeout) { return false }
        return runtime == nil && rule == nil || deliver([.int(2), .int(0)]) != nil
    }
    deinit { stopSources(); cancelPageCalls(); cancelWake?(); Self.lock.withLock { Self.hosts[id] = nil } }
    package private(set) var measuringMedia: UInt64?
    static let ask: LoomPageAsk = { LoomRustSession.handleAsk($0, $1, $2, $3) }

    private static func handleAsk(_ host: UInt64, _ kind: UInt32, _ request: UInt64, _ length: Int) {
        let session = host == 0 ? nil : lock.withLock { hosts[host]?.session }
        guard host == 0 || session != nil else { return }
        let wasAnswering = session?.answering ?? false
        session?.answering = true
        defer { session?.answering = wasAnswering }
        let runtime = session?.runtime
        let environment = host == 0 ? Thread.current.threadDictionary[VM.hostKey] as? LoomEnvironment
            : session?.projection?.environment ?? session?.environment ?? session?.rule?.environment
        var bytes = [UInt8](repeating: 0, count: length)
        guard loom_bridge_read(request, &bytes, length) else { return }
        var reader = LoomRustReader(bytes), answer: [UInt8]?
        if session?.projection != nil && ![0, 1, 2, 6, 10, 12, 13, 15, 16, 21].contains(kind) { return }
        switch kind {
        case 2:
            guard let name = reader.text(), let args = reader.values(), reader.isAtEnd else { return }
            if let session, let projection = session.projection {
                guard let fn = runtime?.document.functions.firstIndex(of: name) else { return }
                answer = LoomRustPacket(projection.environment.host(Int32(fn), args)).bytes
            } else if let session {
                var value: Value? = runtime?.answer(function: name, args) ?? session.rule?.answer(name, args)
                if value == nil { value = LoomStandardLibrary.environmentQueries[name]?(args, environment) }
                if value == nil, LoomTextMeasure.standardQueryNames.contains(name) { value = LoomTextMeasure.query(name, args, environment: environment) }
                if value == nil, name == "time.media" { value = .double(session.windowClock?.media() ?? LoomTraceClock.uptime()) }
                if value == nil { value = LoomStandardLibrary.scopedPluginQueries[name]?(args, runtime?.delegate) }
                answer = value.map { LoomRustPacket($0).bytes }
            } else if name.hasPrefix("expression.f"), let index = Int32(name.dropFirst("expression.f".count)) {
                answer = LoomRustPacket(environment?.host(index, args) ?? .null).bytes
            }
        case 4:
            guard let session else { return }
            let message = String(decoding: bytes, as: UTF8.self)
            if let owner = session.owner { owner.reason = message } else { NSLog("Loom page session %@", message) }
        case 12: answer = environment.map { Array($0.localized(String(decoding: bytes, as: UTF8.self)).utf8) }
        case 32:
            session?.answering = wasAnswering
            var link = "", secret: (name: String, text: String)?
            guard session?.deliver(&reader, nil, [.string("input"), .list([])], { rest in
                link = rest.text() ?? ""
                if !rest.isAtEnd, let name = rest.text(), let text = rest.text() { secret = (name, text) }
            }) != nil else { return }
            if let secret { runtime?.submitsSecret?(secret.name, secret.text) }
            if !link.isEmpty { runtime?.handle("link", [.string(link)]) }
        case 33: answer = runtime?.answersWindow?(bytes)
        case 29:
            guard let page = session?.handle?.id, let host = session?.text as? LoomHostLinkMeasurer, !host.secrets.isEmpty, let name = reader.text(), reader.isAtEnd else { return }
            let text = host.secrets[name]
            var value = Array((text ?? "").utf8)
            value.append(text == nil ? 0 : 1)
            for shift in stride(from: 0, to: 64, by: 8) { value.append(UInt8(truncatingIfNeeded: page &>> shift)) }
            answer = value
        case 21:
            guard let key = reader.text(), let args = reader.values(), reader.isAtEnd else { return }
            answer = environment?.formatted(key, args).map { Array($0.utf8) }
        case 24:
            guard let name = reader.text(), let color = session?.gradientSpaces?.color(name) else { return }
            var colors: [Value] = []
            while let y = reader.double() {
                guard let c = color(CGFloat(y)).srgbComponents else { return }
                colors.append(.list([c.x, c.y, c.z, c.w].map(Value.double)))
            }
            answer = LoomRustPacket(.list(colors)).bytes
        case 16:
            if let session, !session.formats { (session.formats, _) = (true, systemListeners) }
            answer = LoomFormatters.answer(&reader, environment)
        case 15 where session == nil: answer = reader.text().map { [LoomSymbolAvailability.isAvailable($0, host: environment) ? 1 : 0] }
        case 15: answer = reader.text().map { [(environment?.drawsSymbol($0) ?? LoomSymbolAvailability.isAvailable($0)) ? 1 : 0] }
        case 13 where session == nil || session?.projection != nil: answer = reader.text().flatMap { environment?.imageSize($0) }.map(LoomRustPacket.size)
        case 13: answer = reader.text().flatMap { runtime?.imageSizes?($0) ?? session?.rule?.imageSizes?($0) ?? environment?.imageSize($0) }.map(LoomRustPacket.size)
        case 11:
            guard let runtime, let node = reader.count().flatMap(Int32.init(exactly:)), let id = reader.integer(8), let key = reader.value(), let item = reader.value(), reader.isAtEnd else { return }
            answer = [runtime.preparePageRow(id, node: node, key: key, item: item) ? 1 : 0]
        case 7:
            guard let session, let runtime, let slot = reader.count(), let start = reader.count(), let count = reader.count(), reader.isAtEnd,
                  runtime.document.state.indices.contains(slot), case let .list(items) = runtime.slotValue(slot),
                  start <= items.count, count <= items.count - start else { return }
            if start == 0 { session.rowsAhead = LoomRowsAhead(items, after: count) }
            else if session.rowsAhead?.take(start ..< start + count, { _ = loom_page_answer(request, $0, $1) }) == true { return }
            let n = LoomRustPacket.encodeChunk(items, range: start ..< start + count, into: &session.chunks, shapes: &session.chunkShapes)
            _ = loom_page_answer(request, session.chunks, n)
            return
        case _ where session?.projection != nil: answer = session?.projection?.text?.pageMeasurement(kind, reader)
        default:
            guard let session else { return }
            if kind == 5 { var media = reader; session.measuringMedia = media.slice(16).flatMap { _ in media.integer(8) } }
            answer = session.owner?.answer(kind, reader) ?? session.text?.pageMeasurement(kind, reader)
            session.measuringMedia = nil
        }
        if session?.projection?.environment.takeRefusal() == true { return }
        if let answer { _ = loom_page_answer(request, answer, answer.count) }
    }
    package private(set) var failure: Error? {
        didSet { if let error = failure as? LoomPageFailure, error.isLimit { page?.exceeded = actionError ?? String(describing: error) } }
    }
    package func access(_ page: UInt64, revision: UInt64, part: UInt32, command: UInt32, arguments: [Value], reply: ((inout LoomRustReader) -> Void)? = nil) -> Bool {
        guard let handle, handle.id == page else { return false }
        let previous = runtime?.observedPageState, bytes = LoomRustPacket(.list(arguments)).bytes
        do {
            var reader = try LoomRustReader(handle.use { loom_page_accessibility_action($0, revision, part, command, bytes, bytes.count) }.bytes())
            return deliver(&reader, previous, [], reply) != nil
        } catch { failure = error; return false }
    }

    package func editingField(_ editor: Value) -> Element? {
        guard var reply = request([.string("editing"), editor, .string("owner")], observing: true), let id = reply.integer(8), reply.isAtEnd else { return nil }
        return instances[id]
    }
    package func request(_ command: [Value], observing: Bool = false) -> LoomRustReader? {
        guard let handle else { failure = LoomPageFailure.stale; return nil }
        failure = nil
        do {
            if observing { return try LoomRustReader(handle.observation(command)) }
            stepFollower?.willStep()
            defer { stepFollower?.willStep() }
            let packet = [UInt8]("LPS1".utf8) + LoomRustPacket(.list(command), compact: true).bytes
            let call = command.first == .string("focusKey") || command.first?.asString?.hasPrefix("pointer") == true ? loom_page_input : loom_page_advance
            return try LoomRustReader(handle.use { call($0, packet, packet.count) }.bytes())
        } catch LoomPageFailure.elementLimit { failure = LoomPageFailure.elementLimit; runtime?.exceeded = "more than \(runtime?.maximumElements ?? LoomRuntimeLimits.elements) elements"; return nil }
        catch { failure = error; return nil }
    }
    private func readPlatformNodes() -> Bool {
        guard var reader = handle?.observe([.string("platformNodes"), .bool(document.hasRowPins)]),
              let drops = reader.byte(), let count = reader.count() else { return false }
        var nodes: [Int32: Element] = [:], current: [UInt64: Element] = [:], lists: [Element] = []
        for _ in 0..<count {
            guard let id = reader.integer(8), let index = reader.count(), let kind = reader.byte().flatMap(NodeKind.init(rawValue:)),
                  let locals = kind == .forEach ? reader.values() : [], let parent = reader.count(), let props = reader.properties() else { return false }
            let item = Element(node: Int32(index), kind: kind, locals: locals)
            item.updateStyle { style in for (key, value) in props { style.apply(key, value) } }
            if parent != UInt32.max {
                guard let owner = nodes[Int32(truncatingIfNeeded: parent)] else { return false }
                item.attach(to: owner)
            }
            if item.kind.isScroll || item.kind == .forEach { item.scrollInstance = id }
            if item.kind == .forEach { item.lazyRows = []; lists.append(item) }
            if item.kind == .media { projectedMedia.append(item) }
            nodes[item.node] = item
            current[id] = item
        }
        guard let tree = nodes[document.root], reader.isAtEnd else { return false }
        dropTargets = drops != 0
        lazyForEaches = lists
        instances = current
        root = tree
        liveElements = current.count
        stats.elements &+= current.count
        return true
    }
    package func stateChanges(since cursor: inout Value) -> [String]? {
        guard var reader = request([.string("stateChanges"), cursor]), let page = reader.integer(8), let revision = reader.integer(8),
              let slots = reader.counts(), reader.isAtEnd, slots.allSatisfy(document.state.indices.contains) else { return nil }
        cursor = .list([.int(Int(truncatingIfNeeded: page)), .int(Int(truncatingIfNeeded: revision))])
        return slots.map { document.state[$0].name }
    }
    package func carriedSlots() -> Set<String>? {
        guard let handle else { return nil }
        var cursor = Value.list([.int(Int(truncatingIfNeeded: handle.id)), .int(1)])
        guard let written = stateChanges(since: &cursor) else { return nil }
        return suppliedSlots.union(written)
    }
    package func snapshot() -> [Value] {
        let count = document.state.count
        var reader = request([.string("read"), .null])
        guard let values = reader?.values(), values.count == count, reader?.isAtEnd == true else { return Array(repeating: .null, count: count) }
        return values
    }
    private func value(_ command: [Value]) -> Value {
        guard var reader = request(command), let value = reader.value(), reader.isAtEnd else { return .null }
        return value
    }
    package func listCount(_ slot: Int) -> Int? { value([.string("listCount"), .int(slot)]).asInt }
    package func read(_ slot: Int) -> Value { value([.string("read"), .int(slot)]) }
    package func evaluate(_ expression: Int32, _ locals: [Value]) -> Value { value([.string("eval"), .int(Int(expression)), .list(locals)]) }
    @discardableResult package func send(_ event: [Value]) -> [Int] {
        if event.first == .int(10) { dirty = true }
        return deliver(event) ?? []
    }
    package var beforeRowChange: (() -> Void)?
    package func deliver(_ event: [Value], timed: Bool = true, reply: ((inout LoomRustReader) -> Void)? = nil) -> [Int]? {
        if event.first == .int(0), event.count >= 3, case let .list(rows) = event[2], runtime?.trust == .app, Thread.isMainThread { owner?.prepareTail(spans: rows) }
        if event.first == .int(7) { owner?.captureMoves(event) }
        beforeRowChange?()
        let eventTime = elapsed
        clock = max(clock, event.first != .int(2) && eventTime == due ? due.nextDown : eventTime)
        if timers == nil, windowClock == nil, owner == nil, timerClock != nil || runtime != nil && LoomActionTimers.scheduleFactory != nil {
            timers = LoomActionTimers(clock: timerClock)
        }
        return accept([.string("send"), timed ? moment() : .null, .list(event), .bool(timers != nil)], reply: reply)
    }
    package static func common(_ old: [Value], _ new: [Value]) -> (head: Int, tail: Int) {
        let most = min(old.count, new.count), head = (0 ..< most).first { old[$0] != new[$0] } ?? most
        let rest = most - head, oldEnd = old.count - 1, newEnd = new.count - 1
        let tail = (0 ..< rest).first { old[oldEnd - $0] != new[newEnd - $0] }
        return (head, tail ?? rest)
    }
    func setAwaitTimeout(_ seconds: Double) -> Bool { request([.string("awaitTimeout"), .double(seconds)]) != nil }
    private var leasedLists: [Int32] = [], rowMotion: Double?, usesHeightHints = false
    package func moveRows(_ duration: Double) { rowMotion = duration; dirty = true }
    package func stopPageRows() {
        guard let runtime, !leasedLists.isEmpty else { return }
        leasedLists = []
        _ = request([.string("leaseLists"), .list([])])
        _ = request([.string("retireRows"), .list([])])
        runtime.releasePageRows()
        finishPageRows(runtime)
    }
    private func finishPageRows(_ runtime: LoomRustSession) { if runtime.hasPendingLazyRowRemovals, owner?.finishPageRows() == nil { runtime.finishLazyRowRemovals([]) } }
    package func retirePageRows(afterProjection: Bool = false) {
        guard let runtime, runtime.hasLazyRowResources, var reply = request([.string("retireRows"), .list(leasedLists.map { .int(Int($0)) })]) else { return }
        while let id = reply.integer(8) { runtime.releasePageRow(id) }
        if !afterProjection { finishPageRows(runtime) }
    }
    package func leasePageRows(_ nodes: [Int32]) -> Bool {
        guard nodes != leasedLists else { return true }
        guard request([.string("leaseLists"), .list(nodes.map { .int(Int($0)) })]) != nil else { return false }
        leasedLists = nodes
        return true
    }
    private func hostHeights(_ list: Element, _ hint: (Element, Value) -> CGFloat?) -> [CGFloat]? {
        guard !document.node(list.node, is: LOOM_NODE_ROWS_SIZED),
              case let .list(items) = value([.string("rowItems"), .int(Int(list.node))]) else { return nil }
        return items.map { item in hint(list, item).flatMap { $0.isFinite && $0 >= 0 ? LoomRowGeometry.stored($0) : nil } ?? 0 }
    }

    package func render(_ settings: [Value], _ scrolls: [Value], theme: (Value, Value)? = nil, pins: LoomPinLayers? = nil) -> Bool {
        if let owner, !leasePageRows(owner.leasedLists) { return false }
        if let runtime, usesHeightHints != (runtime.rowHeightHint != nil) || dirty && usesHeightHints {
            let hints = runtime.lazyForEaches.compactMap { list -> Value? in
                let node = Value.int(Int(list.node))
                guard let hint = runtime.rowHeightHint, let heights = hostHeights(list, hint) else { return nil }
                return .list([node, .list(heights.map { .double(Double($0)) })])
            }
            guard request([.string("rowHeights"), .list(hints)]) != nil else { return false }
            usesHeightHints = runtime.rowHeightHint != nil
        }
        dirty = false
        var command: [Value] = [.string("render"), .list(settings), .list(scrolls)]
        if let theme { command.append(.list([theme.0, theme.1])) }
        if let rowMotion { command.append(.double(rowMotion)); self.rowMotion = nil }
        if let pins {
            command.append(pins.settings)
            var read = false
            guard accept(command, reply: { read = pins.read(&$0) }) != nil, read else { dirty = true; return false }
        } else {
            guard accept(command) != nil else { dirty = true; return false }
        }
        onRendered?()
        return true
    }
    package func drop(_ contents: LoomDropContents, phase: String, at point: CGPoint) -> Bool {
        var taken = false
        _ = accept([.string("drop"), .string(phase), .double(point.x), .double(point.y), .int(Int(contents.kinds)),
                    .list(contents.files.map(Value.string)), .string(contents.text), .string(contents.board)], reply: { taken = $0.byte() == 1 })
        return taken
    }

    private(set) var formats = false
    private static let systemListeners = LoomFormatters.changes.map {
        NotificationCenter.default.addObserver(forName: $0, object: nil, queue: .main) { _ in
            let packet = [UInt8]("LPS1".utf8) + LoomRustPacket(.list([.string("send"), .null, .list([.int(10)])]), compact: true).bytes
            _ = loom_page_advance(0, packet, packet.count)
            for session in lock.withLock({ hosts.values.compactMap(\.session) }) where session.formats { session.runtime?.refreshEnvironment() }
        }
    }

    private lazy var measuresText = document.functions.contains(where: LoomTextMeasure.standardQueryNames.contains)
    private var givenFonts: (key: Int?, table: Value) = (nil, .null)
    private weak var fontSource: LoomEnvironment?

    private func newFonts() -> (key: Int?, table: Value)? {
        #if LOOM_PORTABLE
        guard measuresText || rule == nil else { return nil }
        #else
        guard opening == .direct else { return nil }
        #endif
        let environment = environment ?? rule?.environment, key = environment?.textFontsKey
        if environment !== fontSource {
            fontSource = environment
            givenFonts.key = nil
        }
        guard key == nil || key != givenFonts.key else { return nil }
        let table = environment?.textFonts ?? .null
        if table != givenFonts.table { return (key, table) }
        givenFonts.key = key
        return nil
    }

    fileprivate func giveFonts() {
        guard let fonts = newFonts() else { return }
        let given = givenFonts
        givenFonts = fonts
        if deliver([.int(10), fonts.table], timed: false) == nil { givenFonts = given } else { stats.fontTables &+= 1 }
    }

    package func accept(_ command: [Value], opening: ((inout LoomRustReader, () -> [Int]?) -> [Int]?)? = nil, reply: ((inout LoomRustReader) -> Void)? = nil) -> [Int]? {
        giveFonts()
        let previous = runtime?.observedPageState
        let sending = command.first == .string("send")
        var packet = command
        if sending, previous != nil { packet.append(.bool(true)) }
        guard runtime != nil || rule != nil, var reader = request(packet) else {
            wallAhead = .nan
            return nil
        }
        guard let opening else { return deliver(&reader, previous, command, reply) }
        guard let size = reader.count(), var anchor = reader.slice(size) else { return nil }
        return size == 0 ? deliver(&reader, previous, command, reply) : opening(&anchor) { deliver(&reader, previous, command, reply) }
    }

    fileprivate func schedule(_ deadline: Double) {
        guard deadline != due else { return }
        let cancel = cancelWake
        (due, cancelWake) = (deadline, nil)
        cancel?()
        defer { followWall() }
        guard deadline.isFinite, page == nil || windowClock == nil else { return }
        let wake = { [weak self] in
            guard let self, self.due == deadline else { return }
            self.clock = max(self.clock, deadline)
            self.schedule(.infinity)
            self.wake()
        }
        if timers == nil, let cancel = timerClock?(.after, max(0, deadline - clock), wake) {
            cancelWake = cancel
            if let runtime { runtime.delegate?.loomRuntimeWillScheduleActions(runtime) }
        } else {
            let timer = DispatchSource.makeTimerSource(queue: .main), wait = max(0, deadline - elapsed)
            timer.setEventHandler(handler: wake)
            timer.schedule(deadline: .now() + wait, leeway: Self.leeway(wait))
            timer.resume()
            cancelWake = timer.cancel
        }
    }

    private static func leeway(_ wait: Double) -> DispatchTimeInterval { .milliseconds(Int(min(wait * 100, 50))) }

    private func followWall() {
        wallTimer?.cancel()
        wallTimer = nil
        guard wallClocks > 0, cancelWake != nil, LoomStandardLibrary.wallTime == nil else { return }
        let timer = DispatchSource.makeTimerSource(queue: .main), deadline = due, wait = max(0, deadline - elapsed)
        timer.setEventHandler { [weak self] in
            if let self, self.due == deadline, deadline - self.elapsed > 0.1 { self.wake() }
        }
        timer.schedule(wallDeadline: .now() + wait, leeway: Self.leeway(wait))
        timer.resume()
        wallTimer = timer
    }

    private func watchWall(_ args: [Value], _ call: LoomCall, emit: @escaping (Value) -> Void) -> () -> Void {
        guard args.count < 2 || args[1].isTruthy else { return {} }
        wallClocks += 1
        return { [weak self] in self?.wallClocks -= 1 }
    }

    private func release(_ command: [Value]) {
        var reply = request(command)
        if let deadline = reply?.double(), deadline > -.infinity { schedule(deadline) }
    }

    private func wake() {
        let changed = send([.int(2), .int(0)])
        guard let runtime else { return }
        if changed.isEmpty, runtime.awaitsFlush { runtime.delegate?.loomRuntimeNeedsFlush(runtime) }
        for source in document.sources where changed.contains(Int(source.slot)) && runsInRust(source) {
            runtime.traceInput?("source", document.state[Int(source.slot)].name, [read(Int(source.slot))])
        }
    }

    package func acceptInput(_ bytes: inout [UInt8], events: [[Value]]) -> Bool {
        var tail = LoomRustReader(bytes, start: bytes.count - 4)
        let footer = tail.count() ?? 0
        let end = footer & 0x7fff_ffff
        guard bytes.starts(with: "LPU1".utf8), end >= 4, end <= bytes.count - 4 else { failure = LoomPageFailure.invalid; return false }
        var result = LoomRustReader(bytes, start: end, count: bytes.count - 4)
        guard Self.acceptReport(&result, session: self, panels: footer != end, events: events) else { return false }
        bytes.removeLast(bytes.count - end)
        return true
    }

    static func acceptReport(_ reader: inout LoomRustReader, session: LoomRustSession? = nil, panels: Bool, events: [[Value]]? = nil) -> Bool {
        guard let page = session ?? reader.integer(8).flatMap({ id in lock.withLock { hosts[id]?.session } }) else { return false }
        guard let placements: [(UInt64, Value)] = panels ? reader.items(minimum: 60, { record in
            guard let id = record.integer(8), var values = record.slice(52),
                  let matrix = values.items(minimum: 8, { $0.double() }),
                  matrix.count == 6, matrix.allSatisfy(\.isFinite) else { return nil }
            return (id, .list(matrix.map(Value.double)))
        }) : [] else { page.failure = LoomPageFailure.invalid; return false }
        if !reader.isAtEnd {
            guard let events, page.deliver(&reader, nil, [.string("input"), .list(events.first ?? [])], nil) != nil else { return false }
        }
        for (id, matrix) in placements { page.instances[id]?.updateStyle { $0.transform = matrix } }
        return true
    }

    func deliver(_ reader: inout LoomRustReader, _ previous: [Value]?, _ command: [Value], _ reply: ((inout LoomRustReader) -> Void)?) -> [Int]? {
        failure = LoomPageFailure.invalid
        let slots = document.state.count
        guard let ms = reader.count(), let deadline = reader.double(), deadline > -.infinity, let changed = reader.counts(),
              (changed.last ?? -1) < slots, zip(changed, changed.dropFirst()).allSatisfy(<), let effects = reader.count() else { return nil }
        var actions: [() -> Void] = []
        var activated = false, ranAction = false
        for _ in 0 ..< effects {
            guard let tag = reader.byte(), tag <= 9 || tag == 128 || tag == 130 || tag == 131 else { return nil }
            let kind = tag & 127
            activated = activated || tag >= 128
            ranAction = ranAction || kind == 2
            if kind == 5 || kind == 6 {
                guard let id = reader.integer(8), id <= Int.max, let timers else { return nil }
                if kind == 6 { actions.append { timers.cancel(id) }; continue }
                guard let type = reader.byte().flatMap(LoomTimerKind.init(rawValue:)), let seconds = reader.double(), (0...3600).contains(seconds) else { return nil }
                actions.append { timers.host(id, type, seconds) { [weak self] in
                    guard let self else { return }
                    self.clock = max(self.clock, self.elapsed)
                    _ = self.accept([.string("tick"), .int(Int(id)), self.moment()])
                } }
                continue
            }
            if kind == 9 {
                guard let number = reader.integer(8), let landed = reader.byte() else { return nil }
                actions.append {
                    if self.scrollReplies?.end(number, on: self.handle?.id, landed: landed != 0) == true, let runtime = self.runtime { runtime.delegate?.loomRuntimeNeedsFlush(runtime) }
                }
                continue
            }
            var request: UInt64 = 0, branch = 0, slot = 0
            if kind <= 1 {
                guard let token = reader.integer(8), token <= Int.max, let index = reader.byte() else { return nil }
                request = token; branch = Int(index)
                if kind == 1 { actions.append { self.pageCalls.removeValue(forKey: PageCallKey(request: token, branch: Int(index)))?.cancel() }; continue }
                guard let timeout = reader.double(), timeout > -.infinity else { return nil }
            } else if kind == 4 {
                guard let index = reader.count(), index < slots, let generation = reader.integer(8), generation <= Int.max else { return nil }
                slot = index; request = generation
            }
            guard let name = reader.text(), let args = reader.values() else { return nil }
            actions.append { [request, branch, slot] in
                if kind == 0, self.request([.string("awaiting"), .int(Int(request)), .int(branch)]) == nil { return }
                let outer = self.directInput
                self.directInput = tag >= 128 && self.runtime?.isDirectInputSuppressed != true
                defer { self.directInput = outer }
                if kind == 2, name.hasPrefix("scroll.") {
                    self.pendingScroll = true
                    self.dirty = true
                    if let runtime = self.runtime { runtime.delegate?.loomRuntimeNeedsFlush(runtime) }
                    else { self.page?.onNeedsFlush?() }
                } else if kind == 2, name.hasPrefix("p2d."), let runtime = self.runtime, !self.dirty {
                    self.dirty = true
                    runtime.delegate?.loomRuntimeNeedsFlush(runtime)
                }
                self.effect(kind, name, args, slot, request, branch)
            }
        }
        guard reply != nil || reader.isAtEnd else { return nil }
        failure = nil
        if command.first != .string("send"), activated || !changed.isEmpty || countedPress {
            let kind = command.dropFirst().first?.asList?.first?.asInt
            if trust == .app {
                if activated || !changed.isEmpty && (kind == 0 || kind == 1) { runtime?.countUserAction() }
            } else {
                let pointer = command.first == .string("pointer") || command.first == .string("pointerWithRipples") || command.first == .string("pointerDown")
                let press = pointer && (kind == 0 || kind == 1)
                let repeatPress = press && kind == 1 && countedPress
                if press || pointer && kind == 7 {
                    countedPress = kind == 0 && (activated || !changed.isEmpty) && !isDirectInputSuppressed
                }
                if repeatPress {
                    if activated { runtime?.refreshUserActionUptime() }
                } else if activated || press && !changed.isEmpty {
                    runtime?.countUserAction()
                }
            }
        }
        if !changed.isEmpty { dirty = true; changesFromRender = command.first == .string("render") }
        let pageID = actions.isEmpty ? nil : handle?.id
        schedule(deadline)
        runtime?.pageChanged(changed, animation: Double(ms) / 1000, previous: previous)
        if activated, command.first != .string("send") { owner?.actionStarts() }
        for action in actions {
            guard accepts(pageID) else { return nil }
            action()
        }
        if ranAction, command.first == .string("projectChanges"), currentBindings?.pure.contains(where: { $0 != nil }) == true {
            send([.int(10)])
        }
        if owner == nil, runtime?.delegate != nil || page?.onNeedsFlush != nil {
            let settled = awaitingReply && pendingAwaitCount == 0
            awaitingReply = pendingAwaitCount > 0
            if settled, changed.isEmpty, let runtime { runtime.delegate?.loomRuntimeNeedsFlush(runtime) }
            if settled || !changed.isEmpty { page?.onNeedsFlush?() }
        }
        reply?(&reader)
        return changed
    }
}

extension LoomRustSession {
    package static func listEvent(_ slot: Int, _ field: String?, _ ops: [LoomListOp]) -> [Value] {
        let changes = ops.map { op -> Value in
            switch op {
            case .keyed: return .null
            case let .insert(at, value): return .list([.int(0), .int(at), value])
            case let .update(key, value, at): return .list([.int(1), key, value, at.map(Value.int) ?? .null])
            case let .patch(key, fields, at): return .list([.int(2), key, .record(fields), at.map(Value.int) ?? .null])
            case let .remove(key, at): return .list([.int(3), key, at.map(Value.int) ?? .null])
            case let .move(key, to, from): return .list([.int(4), key, .int(to), from.map(Value.int) ?? .null])
            }
        }
        return [.int(7), .int(slot), field.map(Value.string) ?? .null, .null, .list(changes)]
    }

    func cancelPageCalls() {
        let calls = pageCalls.values
        pageCalls.removeAll()
        for token in calls { token.cancel() }
    }

    public func stopSources() { if !isPreparingLazyRowResource { stopSources(suspending: false) } }

    private func stopSources(suspending: Bool, restart: Bool = false) {
        sourcesStarted = restart
        generation &+= 1
        guard !subscriptions.isEmpty else { return }
        if suspending { suspended = subscriptions.map { $0?.args ?? [] } }
        release([.string("suspend"), .bool(suspending)])
        let old = subscriptions
        subscriptions = []
        for entry in old { entry?.cancel?() }
    }

    public func activateSources() {
        guard !pageRefused, !isPreparingLazyRowResource else { return }
        let next = generation &+ 1
        stopSources(suspending: false, restart: true)
        guard next == generation, !document.sources.isEmpty else { return }
        subscriptions = Array(repeating: nil, count: document.sources.count)
        clock = max(clock, elapsed)
        wallAhead = .nan
        _ = accept([.string("resume"), moment()])
        if generation == next { suspended.removeAll() }
    }

    private func accepts(_ id: UInt64?) -> Bool {
        guard !pageRefused, let id, handle?.id == id else { failure = LoomPageFailure.stale; return false }
        return true
    }

    private func effect(_ kind: UInt8, _ name: String, _ args: [Value], _ slot: Int, _ request: UInt64, _ branch: Int) {
        let pageID = handle?.id
        func sender(_ token: LoomCallToken? = nil) -> (String, [Value]) -> Void {
            { [weak self] name, values in
                DispatchQueue.main.async {
                    guard let self, self.accepts(pageID), token?.isCancelled != true else { return }
                    let event: [Value] = kind == 4 ? [.int(8), .int(slot), .int(Int(request))] : [.int(1)]
                    self.send(event + [.string(name), .list(values)])
                }
            }
        }
        switch kind {
        case 0:
            let key = PageCallKey(request: request, branch: branch)
            let token = LoomCallToken { [weak self] result in
                DispatchQueue.main.async {
                    guard let self, self.accepts(pageID), self.pageCalls.removeValue(forKey: key) != nil else { return }
                    let answer: [Value] = switch result {
                    case let .success(value): [.bool(true), value]
                    case let .failure(error): [.bool(false), error.value]
                    }
                    self.send([.int(5), .int(Int(request)), .int(branch)] + answer)
                }
            }
            pageCalls[key] = token
            guard let index = document.functions.firstIndex(of: name), let bindings = currentBindings, bindings.asyncActions.indices.contains(index), let body = bindings.asyncActions[index] else { return token.fail(.string("unimplemented")) }
            body(args, LoomCall(id: request, origin: origin, trust: trust, token: token, send: sender(token)))
            if token.waivesTimeout, accepts(pageID) { _ = self.request([.string("waive"), .int(Int(request))]) }
        case 2:
            if name == "events.send", args.isEmpty, let scope = libraries?.documentScope ?? documentScope { scope.scheduleDelivery(); return }
            guard let index = document.functions.firstIndex(of: name), let body = currentBindings?.actions[index] else { return }
            body(args, LoomCall(origin: origin, trust: trust, send: sender()))
        case 4:
            guard let i = document.sources.firstIndex(where: { Int($0.slot) == slot }), subscriptions.indices.contains(i),
                  request > (subscriptions[i]?.id ?? 0) else { return }
            let old = subscriptions[i], previous = old?.args ?? (suspended.indices.contains(i) ? suspended[i] : nil)
            subscriptions[i] = (request, args, nil)
            old?.cancel?()
            guard live(i, request, pageID), let subscribe = currentBindings?.sources[Int(document.sources[i].function)] ?? (runsInRust(document.sources[i]) ? watchWall : nil) else { return }
            let slotName = document.state[slot].name
            let call = LoomCall(origin: origin, current: read(slot), previous: previous, trust: trust, send: sender())
            let cancel = subscribe(args, call) { [weak self] value in
                let send = { [weak self] in
                    guard let self, self.live(i, request, pageID) else { return }
                    self.runtime?.traceInput?("source", slotName, [value])
                    self.send([.int(4), .int(slot), .int(Int(request)), value])
                }
                if self?.thread == ObjectIdentifier(Thread.current) { send() } else { DispatchQueue.main.async(execute: send) }
            }
            if live(i, request, pageID) { subscriptions[i]?.cancel = cancel } else { cancel() }
        default:
            if kind == 3 { rule?.onEmit?(name, args) }
            runtime?.pageEvent(kind, name, args)
        }
    }

    func deliverScopeMessage(_ batch: LoomBridgeObject, index: Int) {
        guard !pageRefused, !isPreparingLazyRowResource, hasHandler("message") else { return }
        lastActionError = nil
        _ = batch.use { deliver([.int(13), .int(Int(truncatingIfNeeded: $0)), .int(index)]) }
        if let error = actionError { lastActionError = error }
    }

    private func live(_ index: Int, _ request: UInt64, _ pageID: UInt64?) -> Bool {
        accepts(pageID) && subscriptions.indices.contains(index) && subscriptions[index]?.id == request
    }
}

/// Reads a page against a named rule set of Rust without opening it.
public enum LoomPageRules {
    /// What the set does not allow, or nil. A page that could not be checked is refused.
    public static func violation(_ document: Data, set: String) -> (reason: String, overBudget: Bool)? {
        let config = LoomRustPacket(.list([.null, .null, .null, .null, .null, .string("check"), .string(set)]), compact: true)
        let answered = loom_page_open_hosted([UInt8](document), document.count, UInt32(LoomTrust.untrusted.rawValue), config.bytes, config.bytes.count, 0, LoomRustSession.ask)
        let text = answered.refusal.length > 0 ? (try? answered.refusal.bytes()).map { String(decoding: $0, as: UTF8.self) } : nil
        if answered.answer.reason == LOOM_RULES_KEPT { return nil }
        return (text ?? "the page could not be checked", answered.answer.reason == LOOM_RULE_BUDGET)
    }
}
