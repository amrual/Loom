import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

public final class LoomUserPrelude {
    static let maxRetries = 3
    static let decodedCostFactor = 2
    static let workerStackSize = 16 << 20

    private final class Preparation {
        private let lock = NSLock()
        private var table: Table
        private var completion: (() -> Void)?

        init(key: String, url: URL, seed: Table? = nil, completion: @escaping () -> Void) {
            table = seed ?? Table(key: key, url: url, entries: [:], ineligible: [])
            self.completion = completion
        }

        func record(_ id: String, _ entry: Entry?) {
            lock.withLock { table.record(id, entry) }
        }

        var result: Table { lock.withLock { table } }

        func finish() {
            if let call = lock.withLock({ completion.take() }) { DispatchQueue.main.async(execute: call) }
        }
    }

    private final class Cache {
        let previous: LoomBridgeObject?
        var opened: LoomBridgeObject?

        init(previous: LoomBridgeObject?) {
            self.previous = previous
        }
    }

    private struct Host {
        let cache: Cache
        let resolver: LoomScreenResolver
        let abi: () -> String
        let cacheDirectory: () -> URL?
        let servedKey: (String) -> String
        let screens: (@escaping ([Screen]?) -> Void) -> Void
        let bundled: (folder: URL, abi: String)?
    }

    public static func bundledABI(build: String) -> String { "bundled \(build) \(Document.formatVersion)" }

    private final class ModuleRecorder {
        private let lock = NSLock()
        private var hashes: [String: String] = [:]

        func wrap(_ base: LoomModuleResolver?, folder: String) -> LoomModuleResolver? {
            guard let base else { return nil }
            return { path, importer in
                let module = try base(path, importer), hash = LoomOverrideRecord.sha256(module.text)
                self.lock.withLock { self.hashes[module.id.hasPrefix(folder) ? String(module.id.dropFirst(folder.count)) : module.id] = hash }
                return module
            }
        }

        var recorded: [String: String] { lock.withLock { hashes } }
    }

    private static func run(_ screens: [Screen], name: String, priority: QualityOfService, concurrency: Int, cancelled: @escaping () -> Bool, process: @escaping (Screen) -> Void) {
        let lock = NSLock()
        var work = screens.makeIterator()
        let workers = DispatchGroup()
        for _ in 0..<min(max(1, concurrency), screens.count) {
            workers.enter()
            start(name, priority: priority) {
                defer { workers.leave() }
                while !cancelled(), let screen = lock.withLock({ work.next() }) {
                    autoreleasepool { process(screen) }
                }
            }
        }
        workers.wait()
    }

    private static func start(_ name: String, priority: QualityOfService, _ body: @escaping () -> Void) {
        let worker = Thread(block: body)
        worker.name = "loom.user-prelude." + name
        worker.stackSize = workerStackSize
        worker.qualityOfService = priority
        worker.start()
    }

    private final class WarmPass {
        let open: Set<String>
        private let lock = NSLock()
        private var texts: [ObjectIdentifier: String] = [:]

        init(open: Set<String>) {
            self.open = open
        }

        func text(_ prelude: LoomPreludeText) -> String {
            let id = ObjectIdentifier(prelude)
            if let known = lock.withLock({ texts[id] }) { return known }
            let text = prelude.text
            lock.withLock { texts[id] = text }
            return text
        }
    }

    public static let bundledSigner = LoomOverrideSigner { Data(repeating: 0, count: LoomOverrideSigner.keyLength) }

    public var maxConcurrent = 2, maxBackground = 1
    public var openingBudget: TimeInterval = 0.15
    public var restoresStaleLaunchIndex = false
    public var retryDelay: TimeInterval = 10
    public var onWarm: ((Summary) -> Void)?
    var deliver: ((Set<String>) -> Void)?
    var subscribedIDs: (() -> Set<String>)?

    private let lock = NSLock()
    private let queue = DispatchQueue(label: "loom.user-prelude", qos: .utility)
    private var host: Host?
    private var components: URL?
    private var currentTable: Table?
    private var sourcesUnavailable = false
    private var generation = 0
    private var entries: [String: Entry] { currentTable?.entries ?? [:] }
    private var stashed: [Table] = []
    private var staged: (table: Table?, documents: [String: Resolved])?
    public var stashedCount = 3
    private var rewarming: Set<String> = []
    private var queued: (generation: Int, screens: [String: Screen], compile: (Screen) -> Void)?
    private var openingDeadline: DispatchTime?
    private var late: Set<String> = []
    private let openings = DispatchGroup(), openers = DispatchSemaphore(value: 2)
    private var unreadable: Set<String> = []
    private var retries = 0
    private var compileCount = 0
    private var sourceRequestCount = 0
    private var pending = 0
    private var counts = Counters()
    private var resolved = RetainedDocuments()
    private var childScans = 0
    var retainedCount: Int {
        get { locked { resolved.maxCount } }
        set { locked { resolved.maxCount = newValue } }
    }
    var retainedBytes: Int {
        get { locked { resolved.maxCost } }
        set { locked { resolved.maxCost = newValue } }
    }
    private let sessionKey = Data((0..<LoomOverrideSigner.keyLength).map { _ in UInt8.random(in: 0...255) })
    private var environment: (abi: String, cacheDirectory: URL?)?

    private static let instancesLock = NSLock()
    private static var instances = LoomWeakSet<LoomUserPrelude>()

    public init() {
        Self.instancesLock.withLock { Self.instances.insert(self) }
    }

    static func purgeRetained() {
        let all = instancesLock.withLock { instances.live }
        for prelude in all { prelude.locked { prelude.resolved.dropAll() } }
    }

    private func locked<T>(_ body: () -> T) -> T { lock.withLock(body) }

    public var compiles: Int { locked { compileCount } }

    public var sourceRequests: Int { locked { sourceRequestCount } }

    public var counters: Counters { locked { counts } }

    private func count(_ change: (inout Counters) -> Void) {
        locked { change(&counts) }
    }

    public var isActive: Bool { locked { components != nil } }

    public var isInstalled: Bool { locked { host != nil } }

    var retainedScreens: Int { locked { entries.count + (currentTable?.ineligible.count ?? 0) + rewarming.count } }

    var retainedDocuments: (count: Int, cost: Int) { locked { (resolved.count, resolved.cost) } }

    var childScanCount: Int { locked { childScans } }

    public func install(resolver: LoomScreenResolver, abi: @escaping @autoclosure () -> String, cacheDirectory: @escaping @autoclosure () -> URL?, servedKey: @escaping (String) -> String, screens: @escaping (@escaping ([Screen]?) -> Void) -> Void, warm: Bool = true, bundled: (folder: URL, build: String)? = nil) {
        var resolver = resolver
        resolver.preludeLookup = nil
        locked {
            let cache = Cache(previous: host?.cache.opened ?? host?.cache.previous)
            host = Host(cache: cache, resolver: resolver, abi: abi, cacheDirectory: cacheDirectory, servedKey: servedKey, screens: screens, bundled: bundled.map { ($0.folder, Self.bundledABI(build: $0.build)) })
            environment = nil
        }
        if warm {
            refresh()
        } else {
            restoreLaunchIndex()
        }
    }

    public var isPrimed: Bool { locked { components != nil && !entries.isEmpty } }

    private func activeComponents(_ host: Host) -> (url: URL, text: LoomPreludeText, key: String, skin: LoomScreenResolver.Skin?)? {
        if let components = host.resolver.userComponents() {
            let text = LoomPreludeText(components.prelude)
            return (components.url, text, text.digest(after: ""), nil)
        }
        if let skin = LoomScreenResolver.activeSkin?(), let text = skin.preludeText {
            return (skin.source, text, text.digest(after: "skin-v2\n"), skin)
        }
        return nil
    }

    public func refresh(ids: Set<String>? = nil) {
        guard ids?.isEmpty != true else { return }
        let requested: Int? = locked {
            pending += 1
            guard ids == nil else { return nil }
            generation += 1
            return generation
        }
        queue.async { [weak self] in self?.begin(ids, generation: requested) }
    }

    public func waitUntilIdle(timeout: TimeInterval = 30) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while locked({ pending }) > 0 {
            guard Date() < deadline else { return false }
            if Thread.isMainThread {
                RunLoop.current.run(until: Date().addingTimeInterval(0.01))
            } else {
                Thread.sleep(forTimeInterval: 0.01)
            }
        }
        return true
    }

    private func finish() {
        locked { pending -= 1 }
    }

    public func status(id: String) -> Status {
        let known = locked { components == nil || currentTable?.ineligible.contains(id) == true ? nil : host.map { (host: $0, entry: entries[id], unavailable: sourcesUnavailable, url: components) } }
        guard let known, refusal(id: id, bundled: nil, resolver: known.host.resolver, source: known.url) == nil else { return .inactive }
        return Self.status(known.entry, unavailable: known.unavailable, servedKey: known.host.servedKey(id))
    }

    #if DEBUG
    fileprivate func lookupIssue(_ id: String, resolver: LoomScreenResolver, source: URL) -> (String, String)? {
        locked {
            guard let host, components == source else { return ("not warmed", "inactive skin prelude") }
            guard resolver.documentTrust == host.resolver.documentTrust, resolver.refusesSensitive == host.resolver.refusesSensitive else { return ("refusal", "resolver trust mismatch") }
            if entries[id]?.compiled == .served { return ("unchanged", "same as bundled") }
            return nil
        }
    }
    #endif

    static func libraries(for id: String, skin: LoomScreenResolver.Skin?, resolver: LoomScreenResolver) -> LoomLibraries {
        skin?.keepsSensitiveActions(id) == true ? resolver.libraries : resolver.overrideLibraries
    }

    private func skin(from source: URL?) -> LoomScreenResolver.Skin? {
        guard let source, let skin = LoomScreenResolver.activeSkin?(), skin.source == source else { return nil }
        return skin
    }

    private func refusal(id: String, bundled: Document?, resolver: LoomScreenResolver, source: URL?) -> String? {
        if let skin = skin(from: source) { return resolver.skinRefusal(id: id, bundled: bundled, skin: skin) }
        return resolver.changeRefusal(id: id, bundled: bundled)
    }

    func lookup(id: String, bundled: Document, resolver: LoomScreenResolver, opening: Bool) -> (Document, LoomScreenOrigin)? {
        guard let (url, host, entry, unavailable) = locked({ () -> (URL, Host, Entry?, Bool)? in
            guard let components, let host else { return nil }
            counts.lookups += 1
            return (components, host, entries[id], sourcesUnavailable)
        }) else { return nil }
        guard resolver.documentTrust == host.resolver.documentTrust, resolver.refusesSensitive == host.resolver.refusesSensitive else { return nil }
        defer { prewarmChildren(of: bundled, opening: id, host: host) }
        guard refusal(id: id, bundled: bundled, resolver: resolver, source: url) == nil else {
            if entry != nil { refuse(id) }
            return nil
        }
        let selected = entry ?? compileOpening(id, opening: opening)
        switch Self.status(selected, unavailable: unavailable, servedKey: host.servedKey(id)) {
        case let .waiting(reason):
            if selected != nil { rewarm(id) }
            return (bundled, .userPreludeFallback(url, reason))
        case let .fallback(reason): return (bundled, .userPreludeFallback(url, reason))
        case .inactive: return nil
        case .applied: break
        }
        guard let selected, selected.compiled.hasDocument else { return nil }
        guard let memo = retained(id: id, entry: selected, host: host) else {
            locked { _ = unreadable.insert(id) }
            rewarm(id)
            return (bundled, .userPreludeFallback(url, Self.missingReason))
        }
        let trust = resolver.documentTrust
        let active = skin(from: url)
        let refusesSensitive = resolver.refusesSensitive && active?.official != true
        let checksSkin = active != nil
        if let verdict = locked({ memo.verdict }), verdict.matches(bundled, trust: trust, refusesSensitive: refusesSensitive, checksSkin: checksSkin) {
            return verdict.problem.map { (bundled, .userPreludeFallback(url, $0)) } ?? (memo.document, .userPrelude(url))
        }
        count { $0.contractChecks += 1 }
        let document = memo.document
        var problem = Self.libraries(for: id, skin: active, resolver: resolver).violation(document, trust: trust) ?? LoomScreenResolver.contractViolation(document, against: bundled)
        if problem == nil, active?.official == true, document.functions != bundled.functions {
            let added = document.functions.filter { !bundled.functions.contains($0) }
            problem = resolver.libraries.refusingSensitive().violation(functionNames: added, trust: trust)
        }
        if problem == nil, checksSkin, !LoomScreenContract(bundled).accepts(LoomScreenContract(document)) {
            problem = "screen contract changed"
        }
        let verdict = Verdict(bundled: bundled.identityToken, trust: trust, states: bundled.state.count, refusesSensitive: refusesSensitive, checksSkin: checksSkin, problem: problem)
        locked { memo.verdict = verdict }
        return problem.map { (bundled, .userPreludeFallback(url, $0)) } ?? (document, .userPrelude(url))
    }

    private func takeQueued(_ id: String, entering group: DispatchGroup? = nil) -> (() -> Void)? {
        locked {
            guard queued?.generation == generation, let compile = queued?.compile, let screen = queued?.screens.removeValue(forKey: id) else { return nil }
            group?.enter()
            return { autoreleasepool { compile(screen) } }
        }
    }

    private func compileOpening(_ id: String, opening: Bool) -> Entry? {
        guard Thread.isMainThread, opening || openingDeadline != nil, let compile = takeQueued(id, entering: openings) else { return nil }
        let deadline = openingDeadline ?? .now() + openingBudget, done = DispatchSemaphore(value: 0)
        if openingDeadline == nil { DispatchQueue.main.async { self.openingDeadline = nil } }
        openingDeadline = deadline
        late.insert(id)
        Self.start("opening", priority: .userInteractive) { [self] in
            openers.wait()
            compile()
            openers.signal()
            openings.leave()
            done.signal()
            DispatchQueue.main.async { if self.late.remove(id) != nil { self.deliver?([id]) } }
        }
        _ = done.wait(timeout: deadline)
        let entry = locked { entries[id] }
        if entry != nil { late.remove(id) }
        return entry
    }

    private func retained(id: String, entry: Entry, host: Host, use: Use = .open) -> Resolved? {
        let hit: Resolved? = locked {
            if let memo = staged?.documents[id], memo.key == entry.key { return memo }
            return resolved.find(id, key: entry.key, use: use)
        }
        if let hit { return hit }
        guard let memo = document(for: entry, id: id, host: host, counting: !use.isPrewarm) else { return nil }
        return locked { entries[id] == entry ? resolved.keep(memo, id: id, use: use) : memo }
    }

    private func prewarmChildren(of document: Document, opening id: String, host: Host) {
        let token = document.identityToken
        guard locked({ components != nil && !resolved.isSettled(id, document: token) }) else { return }
        let wanted: [String] = locked {
            guard components != nil else { return [] }
            childScans += 1
            return resolved.startPrewarming(document.screenNames, of: id, document: token, entries: entries)
        }
        guard !wanted.isEmpty else { return }
        locked { pending += 1 }
        queue.async { [weak self] in
            guard let self else { return }
            for child in wanted { self.prewarm(child, host: host) }
            self.finish()
        }
    }

    private func prewarm(_ id: String, host: Host) {
        defer { locked { resolved.finishPrewarming(id) } }
        guard let entry = locked({ entries[id] }) else { return }
        autoreleasepool { _ = retained(id: id, entry: entry, host: host, use: .prewarm(evicting: false)) }
    }

    private func clear() {
        if let currentTable, !currentTable.entries.isEmpty || !currentTable.ineligible.isEmpty { stash(currentTable) }
        (currentTable, rewarming, retries, queued) = (nil, [], 0, nil)
        resolved.dropAll()
    }

    public func componentsChanged() {
        lock.lock()
        guard let host else { return lock.unlock() }
        generation += 1
        let changing = generation
        clear()
        let wasActive = components != nil
        components = host.resolver.componentsURL.flatMap { FileManager.default.fileExists(atPath: $0.path) ? $0 : nil }
        lock.unlock()
        let user = activeComponents(host)
        let released: Bool = locked {
            if generation == changing, let user, let table = takeStashed(key: user.key, url: user.url) {
                restore(table)
            }
            return wasActive && components == nil
        }
        if released { relieveAllocator() }
        refresh()
    }

    private func stash(_ table: Table) {
        stashed.removeAll { $0.key == table.key && $0.url == table.url }
        guard stashedCount > 0, !table.entries.isEmpty || !table.ineligible.isEmpty else { return }
        stashed.insert(table, at: 0)
        if stashed.count > stashedCount { stashed.removeLast(stashed.count - stashedCount) }
    }

    private func takeStashed(key: String, url: URL) -> Table? {
        if let table = staged?.table, table.key == key, table.url == url {
            stashed.removeAll { $0.key == key && $0.url == url }
            return table
        }
        guard let index = stashed.firstIndex(where: { $0.key == key && $0.url == url }) else { return nil }
        return stashed.remove(at: index)
    }

    private func restore(_ table: Table) {
        components = table.url
        currentTable = table
        resolved.epoch &+= 1
    }

    var stashedKeys: [String] { locked { stashed.map(\.key) } }

    public func isPrepared(_ skin: LoomScreenResolver.Skin) -> Bool {
        guard let text = skin.preludeText else { return true }
        let key = text.digest(after: "skin-v2\n")
        let open = subscribedIDs?() ?? []
        return missing(open, in: locked { known(key: key, url: skin.source) }).isEmpty
    }

    private func known(key: String, url: URL) -> Table? {
        if currentTable?.key == key, components == url { return currentTable }
        return stashed.first { $0.key == key && $0.url == url }
    }

    private func missing(_ open: Set<String>, in table: Table?) -> Set<String> {
        guard let table else { return open }
        let host = locked { self.host }
        return table.missing(open) { host?.servedKey($0) }
    }

    public func prepareSwitch(_ skin: LoomScreenResolver.Skin, cancelled: @escaping () -> Bool, completion: @escaping (Bool) -> Void) {
        guard !cancelled() else { return }
        guard let host = locked({ self.host }), let text = skin.preludeText, host.resolver.userComponents() == nil else {
            return DispatchQueue.main.async { completion(true) }
        }
        let key = text.digest(after: "skin-v2\n")
        let open = subscribedIDs?() ?? []
        prepare(skin, within: nil, cancelled: cancelled) { [self] in
            guard !cancelled() else { return }
            let table = locked { known(key: key, url: skin.source) }
            guard missing(open, in: table).isEmpty else { return completion(false) }
            DispatchQueue.global(qos: .userInitiated).async { [self] in
                var decoded = [String: Resolved]()
                for id in open {
                    guard !cancelled() else { return }
                    guard let entry = table?.entries[id], entry.compiled.hasDocument else { continue }
                    decoded[id] = document(for: entry, id: id, host: host, counting: false)
                    if decoded[id] == nil {
                        locked { stashed.removeAll { $0.key == key && $0.url == skin.source } }
                        return DispatchQueue.main.async { completion(false) }
                    }
                }
                DispatchQueue.main.async { [self, decoded] in
                    guard !cancelled() else { return }
                    let latest = subscribedIDs?() ?? []
                    guard latest.isSubset(of: open), missing(latest, in: table).isEmpty else {
                        return prepareSwitch(skin, cancelled: cancelled, completion: completion)
                    }
                    locked { staged = (table, decoded) }
                    completion(true)
                    locked { staged = nil }
                }
            }
        }
    }

    public func prepare(_ skin: LoomScreenResolver.Skin, within timeout: TimeInterval?, priority: QualityOfService = .userInitiated, cancelled: @escaping () -> Bool = { false }, completion: @escaping () -> Void) {
        guard let host = locked({ self.host }), let text = skin.preludeText, host.resolver.userComponents() == nil else {
            return DispatchQueue.main.async(execute: completion)
        }
        let key = text.digest(after: "skin-v2\n")
        let open = subscribedIDs?() ?? []
        let seed = locked { known(key: key, url: skin.source) }
        let wanted = missing(open, in: seed)
        guard !wanted.isEmpty else { return DispatchQueue.main.async(execute: completion) }
        let worker = DispatchQueue.global(qos: priority == .utility ? .utility : .userInitiated)
        let preparation = Preparation(key: key, url: skin.source, seed: seed, completion: completion)
        if let timeout {
            worker.asyncAfter(deadline: .now() + timeout) { preparation.finish() }
        }
        locked { pending += 1 }
        host.screens { [weak self] list in
            guard let self else { return preparation.finish() }
            worker.async {
                defer {
                    preparation.finish()
                    self.finish()
                }
                guard let list else { return }
                let screens = list.filter { wanted.contains($0.id) }
                for id in wanted.subtracting(screens.map(\.id)) { preparation.record(id, nil) }
                let pass = WarmPass(open: [])
                Self.run(screens, name: "prepare", priority: priority, concurrency: self.maxPreparing, cancelled: cancelled) { screen in
                    for _ in 0...Self.maxRetries {
                        guard !cancelled() else { break }
                        let outcome = self.process(screen, skin: skin, prelude: text, preludeKey: key, generation: 0, host: host, pass: pass, into: preparation)
                        guard case .transient = outcome else { break }
                    }
                }
                let table = preparation.result
                let merged: Set<String> = self.locked {
                    guard self.currentTable?.key == key, self.components == skin.source else {
                        guard var combined = self.known(key: key, url: skin.source) else {
                            self.stash(table)
                            return []
                        }
                        for id in wanted where table.entries[id] != nil || table.ineligible.contains(id) {
                            combined.record(id, table.entries[id])
                        }
                        self.stash(combined)
                        return []
                    }
                    var added = Set<String>()
                    for (id, entry) in table.entries where self.entries[id] == nil && self.currentTable?.ineligible.contains(id) == false {
                        self.currentTable?.entries[id] = entry
                        added.insert(id)
                    }
                    return added
                }
                if !merged.isEmpty { self.deliver?(merged) }
            }
        }
    }

    public var maxPreparing = 4

    private func isCurrent(_ generation: Int) -> Bool {
        locked { self.generation == generation }
    }

    func refuse(_ id: String) {
        locked { if entries[id] != nil { forget(id) } }
    }

    private func forget(_ id: String) {
        resolved.drop(id)
        currentTable?.record(id, nil)
        rewarming.remove(id)
    }

    private func rewarm(_ id: String) {
        if locked({ rewarming.insert(id).inserted }) { refresh(ids: [id]) }
    }

    private func begin(_ requested: Set<String>?, generation requestedGeneration: Int?) {
        guard let host = locked({ self.host }) else { return finish() }
        if let requestedGeneration, !isCurrent(requestedGeneration) { return finish() }
        guard let user = activeComponents(host) else {
            deactivate()
            return finish()
        }
        let key = user.key
        var ids = requested
        var restored: Set<String> = []
        let generation: Int = locked {
            if currentTable?.key != key || components != user.url {
                if requestedGeneration == nil { self.generation += 1 }
                clear()
                ids = nil
                let table = takeStashed(key: key, url: user.url) ?? Table(key: key, url: user.url, entries: [:], ineligible: [])
                restore(table)
                restored = Set(table.entries.keys)
            }
            sourceRequestCount += 1
            return self.generation
        }
        if !restored.isEmpty { deliver?(restored) }
        let started = Date()
        host.screens { [weak self] list in
            guard let self else { return }
            self.queue.async {
                self.warm(list, skin: user.skin, ids: ids, prelude: user.text, preludeKey: key, generation: generation, host: host, started: started)
            }
        }
    }

    private func deactivate() {
        let previous: Set<String> = locked {
            let ids = Set(entries.keys)
            clear()
            components = nil
            generation += 1
            return ids
        }
        if !previous.isEmpty {
            deliver?(previous)
            relieveAllocator()
        }
    }

    private func relieveAllocator() {
        DispatchQueue.main.async { LoomCaches.relieveAllocatorSoon(after: 1) }
    }

    private func warm(_ list: [Screen]?, skin: LoomScreenResolver.Skin?, ids: Set<String>?, prelude: LoomPreludeText, preludeKey: String, generation: Int, host: Host, started: Date) {
        guard isCurrent(generation) else { return finish() }
        guard let list else {
            locked {
                sourcesUnavailable = true
                if let ids { rewarming.subtract(ids) }
            }
            return finish()
        }
        locked { sourcesUnavailable = false }
        let open = subscribedIDs?() ?? []
        let wanted = list.filter { ids?.contains($0.id) ?? true }
        let pass = WarmPass(open: open)
        let tally = Tally()
        func compile(_ screen: Screen) {
            tally.add(process(screen, skin: skin, prelude: prelude, preludeKey: preludeKey, generation: generation, host: host, pass: pass))
        }
        func run(_ screens: [Screen], priority: QualityOfService, concurrency: Int, process: @escaping (Screen) -> Void) {
            Self.run(screens, name: "compile", priority: priority, concurrency: concurrency, cancelled: { !self.isCurrent(generation) }, process: process)
        }
        func advance(_ remaining: ArraySlice<Screen>) {
            if !remaining.isEmpty, self.isCurrent(generation) {
                let batch = remaining.prefix(8)
                run(Array(batch), priority: maxBackground > 1 ? .utility : .background, concurrency: maxBackground) { ids == nil ? self.takeQueued($0.id)?() : compile($0) }
                return self.queue.async { advance(remaining.dropFirst(batch.count)) }
            }
            defer { self.finish() }
            locked { if ids == nil, queued?.generation == generation { queued = nil } }
            openings.wait()
            skin?.preludeText?.pack()
            skin?.protectedPreludeText?.pack()
            guard self.isCurrent(generation) else { return }
            self.completeWarm(tally, count: wanted.count, host: host, full: ids == nil, started: started)
        }
        let later = wanted.filter { !open.contains($0.id) }
        if ids == nil {
            let screens = Dictionary(later.map { ($0.id, $0) }, uniquingKeysWith: { $1 })
            locked { if self.generation == generation { queued = (generation, screens, compile) } }
        }
        run(wanted.filter { open.contains($0.id) }, priority: .utility, concurrency: maxConcurrent, process: compile)
        advance(later[...])
    }

    private func completeWarm(_ tally: Tally, count: Int, host: Host, full: Bool, started: Date) {
        settleCache(host, full: full)
        let transient = tally.transient
        let retry = locked {
            if transient.isEmpty { retries = 0 }
            guard !transient.isEmpty, retries < Self.maxRetries else { return false }
            retries += 1
            pending += 1
            return true
        }
        if retry { queue.asyncAfter(deadline: .now() + retryDelay) { [weak self] in self?.begin(transient, generation: nil) } }
        onWarm?(Summary(screens: count, compiled: tally.compiled, cached: tally.cached, failed: tally.failed, skipped: tally.skipped, unaffected: tally.unaffected, seconds: Date().timeIntervalSince(started)))
        if tally.compiled + tally.cached + tally.unaffected > 0 { relieveAllocator() }
    }

    private func process(_ screen: Screen, skin: LoomScreenResolver.Skin?, prelude: LoomPreludeText, preludeKey: String, generation: Int, host: Host, pass: WarmPass, into preparation: Preparation? = nil) -> Outcome {
        guard preparation != nil || isCurrent(generation) else { return .stale }
        let resolver = host.resolver
        func skip() -> Outcome {
            record(screen, key: "", nil, generation: generation, into: preparation)
            return .skipped
        }
        guard LoomScreenResolver.isValidScreenId(screen.id) else { return skip() }
        var prelude = prelude
        var preludeKey = preludeKey
        if let skin {
            guard resolver.skinRefusal(id: screen.id, bundled: nil, skin: skin) == nil,
                  let chosen = skin.preludeText(for: screen.id) else { return skip() }
            if chosen.protected, chosen.text !== prelude {
                preludeKey = chosen.text.digest(after: "skin-protected\n" + preludeKey + "\n")
                prelude = chosen.text
            }
        } else if resolver.isLocked(screen.id) {
            return skip()
        }
        guard let data = screen.source() else {
            record(screen, key: "", .failure(Self.noSourceReason), generation: generation, into: preparation)
            return .failed
        }
        let source: String
        do { source = try LoomFile.source(data, fileName: screen.id + ".loom") } catch {
            record(screen, key: "", .failure("\(error)"), generation: generation, into: preparation)
            return .failed
        }
        if skin != nil, source.contains("sensitive"), LoomSourceCatalog.isSensitive(source) { return skip() }
        let base = resolver.prelude
        var question: [String: Any] = ["find": screen.id, "folder": screen.folder, "prelude": preludeKey, "source": source.utf8.count, "compares": base != nil,
                                       "keepsSensitive": skin?.keepsSensitiveActions(screen.id) == true]
        var found = find(question, source, host: host)
        if found.first == "changes", let base {
            question["base"] = base.utf8.count
            found = find(question, source + base + pass.text(prelude), host: host)
        }
        let key = found.count > 2 ? found[2] : UUID().uuidString
        if let known = Entry(fields: found) {
            record(screen, key: key, known.compiled, generation: generation, prewarm: pass.open.contains(screen.id) ? host : nil, into: preparation)
            return key.isEmpty ? .unaffected : .cached
        }
        guard preparation != nil || isCurrent(generation) else { return .stale }
        let recorder = ModuleRecorder()
        let compiled: Compiled
        do {
            let libraries = Self.libraries(for: screen.id, skin: skin, resolver: resolver)
            let trust = resolver.documentTrust
            let bytes = try LoomCompilation.encoded(source, prelude: pass.text(prelude), libraries: libraries, trust: trust, modules: recorder.wrap(screen.modules, folder: screen.folder), sourceID: screen.sourceID)
            let functions = try Self.prefixFunctions(of: bytes)
            if let problem = libraries.violation(functionNames: functions, trust: trust) {
                compiled = .failure(problem)
            } else if skin != nil, let base = resolver.prelude,
                      (try? LoomCompilation.encoded(source, prelude: base, libraries: libraries, trust: trust, modules: screen.modules, sourceID: screen.sourceID)) == bytes {
                compiled = .served
            } else {
                compiled = .memory(bytes)
            }
        } catch let failure as LoomCompilation.Failure where failure.transient {
            locked { compileCount += 1 }
            return .transient(screen.id)
        } catch {
            compiled = .failure("\(error)")
        }
        locked { compileCount += 1 }
        let modules = recorder.recorded
        let stored = store(compiled, key: key, id: screen.id, modules: modules, host: host)
        record(screen, key: key, stored, rebuilt: !modules.isEmpty, generation: generation, prewarm: pass.open.contains(screen.id) ? host : nil, into: preparation)
        if case .failure = stored { return .failed }
        return .compiled
    }

    private func record(_ screen: Screen, key: String, _ compiled: Compiled?, rebuilt: Bool = false, generation: Int, prewarm host: Host? = nil, into preparation: Preparation? = nil) {
        let entry = compiled.map { Entry(servedKey: screen.servedKey, key: key, compiled: $0) }
        if let preparation { return preparation.record(screen.id, entry) }
        let (changed, repaired): (Bool, Bool) = locked {
            guard self.generation == generation else { return (false, false) }
            guard let entry else {
                let removed = entries[screen.id] != nil
                forget(screen.id)
                return (removed, false)
            }
            guard components != nil else { return (false, false) }
            rewarming.remove(screen.id)
            let repaired = unreadable.remove(screen.id) != nil
            guard rebuilt || entries[screen.id] != entry else { return (false, repaired) }
            currentTable?.record(screen.id, entry)
            resolved.epoch &+= 1
            if rebuilt || resolved[screen.id]?.key != key { resolved.drop(screen.id) }
            return (true, repaired)
        }
        guard changed || repaired else { return }
        if let host, let entry, entry.compiled.hasDocument {
            let readable = retained(id: screen.id, entry: entry, host: host, use: .prewarm(evicting: true)) != nil
            guard changed || readable else { return }
        }
        deliver?([screen.id])
    }

    private func resolved(_ host: Host) -> (abi: String, cacheDirectory: URL?) {
        if let known = locked({ environment }) { return known }
        let made = (abi: host.abi(), cacheDirectory: host.cacheDirectory())
        locked { environment = made }
        return made
    }

    private func openCache(_ host: Host, index: [String: Any]? = nil) -> (cache: LoomBridgeObject, table: LoomBridgeAnswer)? {
        let own = resolved(host), resolver = host.resolver, bundled = host.bundled
        var request: [String: Any] = ["v": Self.cacheVersion, "abi": own.abi, "trust": Int(resolver.documentTrust.rawValue), "sensitive": resolver.refusesSensitive]
        request["own"] = own.cacheDirectory.map { ["path": $0.path, "abi": own.abi] }
        request["bundled"] = bundled.map { ["path": $0.folder.path, "abi": $0.abi] }
        request["index"] = index
        guard let input = Self.input(request) else { return nil }
        let ownKey = own.cacheDirectory == nil ? [] : [UInt8](resolver.signer?.signingKey ?? sessionKey)
        let bundledKey = bundled == nil ? [] : [UInt8](Self.bundledSigner.signingKey ?? Data())
        func open(_ previous: UInt64) -> LoomPreludeCacheOpening {
            loom_prelude_cache_open(previous, input, input.count, ownKey, ownKey.count, bundledKey, bundledKey.count)
        }
        let opening = host.cache.previous?.use(open) ?? open(0)
        guard let opened = try? LoomBridgeObject(opening.cache) else { return nil }
        return (opened, opening.table)
    }

    private func cache(_ host: Host) -> LoomBridgeObject? {
        if let known = locked({ host.cache.opened }) { return known }
        guard let made = openCache(host)?.cache else { return nil }
        return locked {
            let opened = host.cache.opened ?? made
            host.cache.opened = opened
            return opened
        }
    }

    private static func input(_ request: [String: Any]) -> [UInt8]? {
        (try? JSONSerialization.data(withJSONObject: request)).map { [UInt8]($0) }
    }

    static func prefixFunctions(of data: Data) throws -> [String] {
        struct Reply: Decodable { let functions: [String]?; let error: String?; let offset: Int? }
        let request = Array(#"{"prefix":true}"#.utf8), bytes = [UInt8](data)
        let reply = try JSONDecoder().decode(Reply.self, from: Data(try loom_prelude_cache_store(0, request, request.count, bytes, bytes.count).bytes()))
        if let functions = reply.functions { return functions }
        throw DecodeError(message: reply.error ?? "invalid document", offset: reply.offset ?? 0)
    }

    private func ask(_ request: [String: Any], _ document: [UInt8] = [], host: Host) -> Data? {
        guard let input = Self.input(request) else { return nil }
        let answer = cache(host)?.use { loom_prelude_cache_store($0, input, input.count, document, document.count) }
        return (try? answer?.bytes()).map { Data($0) }
    }

    private func find(_ question: [String: Any], _ texts: String, host: Host) -> [String] {
        ask(question, Array(texts.utf8), host: host).flatMap { try? JSONDecoder().decode([String].self, from: $0) } ?? []
    }

    private func store(_ compiled: Compiled, key: String, id: String, modules: [String: String], host: Host) -> Compiled {
        let entry = Entry(servedKey: "", key: key, compiled: compiled)
        guard let input = Self.input(["id": id, "modules": modules, "entry": entry.fields]) else { return compiled }
        var document: [UInt8] = []
        if case let .memory(data) = compiled { document = [UInt8](data) }
        let isStored = cache(host)?.use { loom_prelude_cache_store($0, input, input.count, document, document.count) }.state == LOOM_BRIDGE_DONE
        return isStored && compiled.isMemory ? .file : compiled
    }

    private func document(for entry: Entry, id: String, host: Host, counting: Bool) -> Resolved? {
        let data: Data
        switch entry.compiled {
        case let .memory(bytes):
            data = bytes
        case .file:
            if counting {
                count {
                    $0.reads += 1
                    $0.verifications += 1
                }
            }
            guard let body = ask(["read": id, "key": entry.key], host: host) else { return nil }
            data = body
        case .failure, .served:
            return nil
        }
        count {
            if counting { $0.decodes += 1 } else { $0.prewarms += 1 }
        }
        guard let document = try? Document(data: data, limits: .bundled) else {
            if entry.compiled == .file { _ = ask(["broken": entry.key], host: host) }
            return nil
        }
        return Resolved(key: entry.key, document: document, cost: data.count * Self.decodedCostFactor)
    }

    private func settleCache(_ host: Host, full: Bool) {
        guard resolved(host).cacheDirectory != nil else { return }
        let skin = LoomScreenResolver.activeSkin?()
        let (table, isSkin, older) = locked { (currentTable, skin != nil && skin?.source == components, stashed.map { $0.entries.values.map(\.key) }) }
        guard let table else { return }
        var request: [String: Any] = [
            "prelude": table.key, "components": table.url.path, "entries": table.entries.mapValues(\.fields),
            "ineligible": Array(table.ineligible), "skin": isSkin,
        ]
        if full { request["older"] = older }
        _ = ask(request, host: host)
    }

    private func restoreLaunchIndex() {
        guard let host = locked({ components == nil ? self.host : nil }), let user = activeComponents(host),
              let opened = openCache(host, index: ["prelude": user.key, "components": user.url.path, "stale": restoresStaleLaunchIndex]) else { return }
        let stored = (try? opened.table.bytes()).flatMap { try? JSONDecoder().decode(StoredTable.self, from: Data($0)) }
        locked {
            host.cache.opened = opened.cache
            guard components == nil, let stored else { return }
            restore(Table(key: user.key, url: user.url, entries: stored.entries.compactMapValues { Entry(fields: $0) }, ineligible: stored.ineligible))
        }
    }
}

extension LoomUserPrelude: LoomPreludeLookup {}

extension LoomScreenResolver {
    public var userPrelude: LoomUserPrelude? {
        get { preludeLookup as? LoomUserPrelude }
        set { preludeLookup = newValue }
    }
}

#if DEBUG
extension LoomScreenResolver {
    public func skinStatus(id: String, document: Document, origin: LoomScreenOrigin) -> [String: String] {
        guard let skin = Self.activeSkin?() else { return ["status": "inactive"] }
        func report(_ status: String, _ reason: String = "") -> [String: String] {
            var result = ["id": skin.source.deletingPathExtension().lastPathComponent, "status": status]
            if !reason.isEmpty { result["reason"] = reason }
            return result
        }
        switch origin {
        case .skin: return report("applied", "replacement")
        case .userPrelude(skin.source): return report("applied")
        case .userPrelude, .override: return report("fallback", "local override")
        case let .rejectedOverride(_, reason): return report("refusal", reason)
        case let .userPreludeFallback(_, reason):
            if [LoomUserPrelude.waitingReason, LoomUserPrelude.changedReason, LoomUserPrelude.missingReason, LoomUserPrelude.sourcesUnavailableReason].contains(reason) {
                return report("not warmed", reason)
            }
            if case .fallback(reason) = userPrelude?.status(id: id) { return report("failure", reason) }
            return report("fallback", reason)
        case .bundled:
            if let reason = skinRefusal(id: id, bundled: document, skin: skin) { return report(skin.failed(id) ? "failure" : "refusal", reason) }
            if !skin.takesOnlyProtectedComponents(id), skin.replacement(id) != nil { return report("fallback", "replacement contract changed") }
            guard let userPrelude else { return report("not warmed", "no prelude worker") }
            if let issue = userPrelude.lookupIssue(id, resolver: self, source: skin.source) { return report(issue.0, issue.1) }
            return report("not warmed", "no skinned document mounted")
        }
    }
}
#endif
