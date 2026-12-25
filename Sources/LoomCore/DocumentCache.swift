import Foundation

struct LoomDocumentScan {
    let hasPagers: Bool
    let declinesFocus: Bool
    let hasLoadMore: Bool
    let hasGeometryBindings: Bool
    let hasBlocksPaging: Bool
    let hasSwallowsScroll: Bool
    let hasDragThresholds: Bool
    let hasBusy: Bool
    let hasConstantBusy: Bool
    let hasTransitions: Bool
    let hasOpacity: Bool
    let hasTabOptOuts: Bool
    let hasAdjustables: Bool
    let nodeTraits: [NodeTraits]

    init(_ document: Document) {
        var hasPagers = false
        var declinesFocus = false
        var hasLoadMore = false
        var hasGeometryBindings = false
        var hasBlocksPaging = false
        var hasSwallowsScroll = false
        var hasDragThresholds = false
        var hasBusy = false
        var hasConstantBusy = false
        var hasTransitions = false
        var hasOpacity = false
        var hasTabOptOuts = false
        var hasAdjustables = false
        for node in document.nodes {
            var hasPager = false
            for p in node.props {
                switch p.key {
                case .pager: hasPager = true
                case .takesFocus: declinesFocus = true
                case .loadMore: hasLoadMore = true
                case .scrollBinding, .geometryBinding: hasGeometryBindings = true
                case .blocksPaging: hasBlocksPaging = true
                case .swallowsScroll: hasSwallowsScroll = true
                case .dragThreshold: hasDragThresholds = true
                case .busy:
                    hasBusy = true
                    if case let .constant(v) = p.value, v.isTruthy { hasConstantBusy = true }
                case .transition: hasTransitions = true
                case .opacity: hasOpacity = true
                case .focusable: hasTabOptOuts = true
                case .onAccessibilityAdjust: hasAdjustables = true
                default: break
                }
            }
            if hasPager, node.kind == .hscroll { hasPagers = true }
        }
        self.hasPagers = hasPagers
        self.declinesFocus = declinesFocus
        self.hasLoadMore = hasLoadMore
        self.hasGeometryBindings = hasGeometryBindings
        self.hasBlocksPaging = hasBlocksPaging
        self.hasSwallowsScroll = hasSwallowsScroll
        self.hasDragThresholds = hasDragThresholds
        self.hasBusy = hasBusy
        self.hasConstantBusy = hasConstantBusy
        self.hasTransitions = hasTransitions
        self.hasOpacity = hasOpacity
        self.hasTabOptOuts = hasTabOptOuts
        self.hasAdjustables = hasAdjustables
        nodeTraits = NodeTraits.table(document.nodes, document.exprs)
    }
}

final class LoomPreparedDocument {
    enum CachedKernel {
        case built(Kernel)
        case failed
    }

    let scan: LoomDocumentScan
    fileprivate let key: ObjectIdentifier
    fileprivate let exprCount: Int
    fileprivate var speculative: [CachedKernel?] = []
    fileprivate var plain: [Int: CachedKernel] = [:]
    fileprivate var bytes = 0
    fileprivate var lastUse: UInt64 = 0
    fileprivate var evicted = false

    init(_ document: Document, key: ObjectIdentifier) {
        scan = LoomDocumentScan(document)
        self.key = key
        exprCount = document.exprs.count
        bytes = LoomPreparedDocument.entryBytes
    }

    static let entryBytes = 256

    func speculativeKernels() -> [CachedKernel?] {
        LoomDocumentCache.registry.withLock { _ in speculative }
    }

    func noteAdopted() {
        LoomDocumentCache.registry.withLock { $0.hits += 1 }
    }

    func cachedKernel(_ index: Int, speculate: Bool) -> CachedKernel? {
        LoomDocumentCache.registry.cachedKernel(self, index, speculate: speculate)
    }

    func kernel(_ index: Int, _ exprs: [Expr], speculate: Bool) -> Kernel? {
        if let cached = cachedKernel(index, speculate: speculate) {
            if case let .built(template) = cached { return template.instance() }
            return nil
        }
        let built = Kernel.build(index, exprs, speculate: speculate)
        LoomDocumentCache.registry.publish(self, index, speculate: speculate, built.map { .built($0.template()) } ?? .failed)
        return built
    }
}

public enum LoomDocumentCache {
    public struct Statistics: Equatable {
        public var documents = 0
        public var kernels = 0
        public var failedKernels = 0
        public var bytes = 0
        public var hits = 0
        public var misses = 0
        public var evictions = 0
    }

    public static var isEnabled: Bool {
        get { registry.withLock { $0.enabled } }
        set {
            registry.withLock { state in
                state.enabled = newValue
                if !newValue { state.removeAll() }
            }
        }
    }

    public static var documentLimit: Int {
        get { registry.withLock { $0.documentLimit } }
        set {
            registry.withLock { state in
                state.documentLimit = max(1, newValue)
                state.trim(keeping: nil)
            }
        }
    }

    public static var byteLimit: Int {
        get { registry.withLock { $0.byteLimit } }
        set {
            registry.withLock { state in
                state.byteLimit = max(0, newValue)
                state.trim(keeping: nil)
            }
        }
    }

    public static var statistics: Statistics {
        registry.withLock { $0.statistics() }
    }

    public static func purge() {
        registry.withLock { $0.removeAll() }
    }

    static func prepared(_ document: Document) -> LoomPreparedDocument? {
        registry.prepared(document)
    }

    static let registry = Registry()

    final class Registry {
        private let lock = NSLock()
        private var state = State()

        final class Entry {
            var owner: LoomDocumentFacts
            let prepared: LoomPreparedDocument

            init(owner: LoomDocumentFacts, prepared: LoomPreparedDocument) {
                self.owner = owner
                self.prepared = prepared
            }
        }

        struct State {
            var enabled = true
            var documentLimit = 32
            var byteLimit = 4 << 20
            var entries: [ObjectIdentifier: Entry] = [:]
            var clock: UInt64 = 0
            var bytes = 0
            var hits = 0
            var misses = 0
            var evictions = 0

            mutating func touch(_ prepared: LoomPreparedDocument) {
                clock &+= 1
                prepared.lastUse = clock
            }

            mutating func trim(keeping kept: ObjectIdentifier?) {
                if let kept, let entry = entries[kept], entry.prepared.bytes > byteLimit {
                    remove(kept)
                    evictions += 1
                }
                while entries.count > documentLimit || bytes > byteLimit {
                    var victim: ObjectIdentifier?
                    var oldest = UInt64.max
                    for (key, entry) in entries where key != kept && entry.prepared.lastUse < oldest {
                        victim = key
                        oldest = entry.prepared.lastUse
                    }
                    guard let victim else { return }
                    remove(victim)
                    evictions += 1
                }
            }

            mutating func removeReleasedDocuments() {
                var released: [ObjectIdentifier] = []
                for (key, entry) in entries where isKnownUniquelyReferenced(&entry.owner) {
                    released.append(key)
                }
                for key in released { remove(key) }
            }

            mutating func remove(_ key: ObjectIdentifier) {
                guard let entry = entries.removeValue(forKey: key) else { return }
                entry.prepared.evicted = true
                bytes -= entry.prepared.bytes
                entry.prepared.bytes = 0
                entry.prepared.speculative = []
                entry.prepared.plain = [:]
            }

            mutating func removeAll() {
                for key in Array(entries.keys) { remove(key) }
            }

            func statistics() -> Statistics {
                var out = Statistics()
                out.documents = entries.count
                for entry in entries.values {
                    for cached in entry.prepared.speculative {
                        switch cached {
                        case .built?: out.kernels += 1
                        case .failed?: out.failedKernels += 1
                        case nil: break
                        }
                    }
                    for cached in entry.prepared.plain.values {
                        if case .built = cached { out.kernels += 1 } else { out.failedKernels += 1 }
                    }
                }
                out.bytes = bytes
                out.hits = hits
                out.misses = misses
                out.evictions = evictions
                return out
            }
        }

        func withLock<T>(_ body: (inout State) -> T) -> T {
            lock.lock()
            defer { lock.unlock() }
            return body(&state)
        }

        func prepared(_ document: Document) -> LoomPreparedDocument? {
            let owner = document.cacheIdentity
            let key = ObjectIdentifier(owner)
            lock.lock()
            guard state.enabled else {
                lock.unlock()
                return nil
            }
            if let entry = state.entries[key] {
                state.touch(entry.prepared)
                lock.unlock()
                return entry.prepared
            }
            lock.unlock()
            let prepared = LoomPreparedDocument(document, key: key)
            return register(prepared, owner: owner)
        }

        func register(_ prepared: LoomPreparedDocument, owner: LoomDocumentFacts) -> LoomPreparedDocument? {
            let key = prepared.key
            lock.lock()
            defer { lock.unlock() }
            guard state.enabled else { return nil }
            if let entry = state.entries[key] {
                state.touch(entry.prepared)
                return entry.prepared
            }
            state.removeReleasedDocuments()
            state.entries[key] = Entry(owner: owner, prepared: prepared)
            state.bytes += prepared.bytes
            state.touch(prepared)
            state.trim(keeping: key)
            return prepared
        }

        func cachedKernel(_ prepared: LoomPreparedDocument, _ index: Int, speculate: Bool) -> LoomPreparedDocument.CachedKernel? {
            lock.lock()
            defer { lock.unlock() }
            let found = speculate ? (index < prepared.speculative.count ? prepared.speculative[index] : nil) : prepared.plain[index]
            if found != nil {
                state.hits += 1
                state.touch(prepared)
            }
            return found
        }

        func publish(_ prepared: LoomPreparedDocument, _ index: Int, speculate: Bool, _ kernel: LoomPreparedDocument.CachedKernel) {
            lock.lock()
            defer { lock.unlock() }
            state.misses += 1
            guard !prepared.evicted else { return }
            var size = 0
            if speculate {
                guard index >= 0, index < prepared.exprCount else { return }
                if prepared.speculative.isEmpty {
                    prepared.speculative = [LoomPreparedDocument.CachedKernel?](repeating: nil, count: prepared.exprCount)
                    size += 32 + prepared.exprCount * MemoryLayout<LoomPreparedDocument.CachedKernel?>.stride
                }
                guard prepared.speculative[index] == nil else { return }
                prepared.speculative[index] = kernel
            } else {
                guard prepared.plain[index] == nil else { return }
                prepared.plain[index] = kernel
                size += 48
            }
            if case let .built(template) = kernel { size += template.retainedBytes }
            prepared.bytes += size
            state.bytes += size
            state.touch(prepared)
            state.trim(keeping: prepared.key)
        }
    }
}
