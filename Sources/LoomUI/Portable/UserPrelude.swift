import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

public final class LoomUserPrelude: LoomPreludeLookup {
    private typealias Fields = [String: Any]
    private typealias Components = (url: URL, text: LoomPreludeText, key: String, skin: LoomScreenResolver.Skin?)

    private final class Host {
        let resolver: LoomScreenResolver
        let abi: () -> String
        let cacheDirectory: () -> URL?
        let servedKey: (String) -> String
        let screens: (@escaping ([Screen]?) -> Void) -> Void
        let bundled: (folder: URL, build: String)?
        var configured = false

        init(resolver: LoomScreenResolver, abi: @escaping () -> String, cacheDirectory: @escaping () -> URL?, servedKey: @escaping (String) -> String, screens: @escaping (@escaping ([Screen]?) -> Void) -> Void, bundled: (folder: URL, build: String)?) {
            self.resolver = resolver
            self.abi = abi
            self.cacheDirectory = cacheDirectory
            self.servedKey = servedKey
            self.screens = screens
            self.bundled = bundled
        }
    }

    private final class Work {
        let pass: Int
        let list: [Screen]
        let user: Components
        let host: Host
        private let lock = NSLock()
        private var texts: [ObjectIdentifier: String] = [:]

        init(_ pass: Int, _ list: [Screen], _ user: Components, _ host: Host) {
            self.pass = pass
            self.list = list
            self.user = user
            self.host = host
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

    public static func bundledABI(build: String) -> String { "bundled \(build) \(Document.formatVersion)" }

    public var maxPreparing = 4
    public var stashedCount: Int {
        get { stats["stashLimit"] as? Int ?? 0 }
        set { ask("limits", ["stashed": max(0, newValue)]) }
    }

    private let lock = NSLock()
    private let worker: LoomBridgeObject?
    private let queue = DispatchQueue(label: "loom.user-prelude", qos: .utility)
    private let pending = DispatchGroup()
    private let openings = DispatchGroup(), openers = DispatchSemaphore(value: 2)
    private var host: Host?
    private var components: URL?
    private var queued: Work?
    private var openingDeadline: DispatchTime?
    private var late: Set<String> = []
    private var counts = Counters()
    private var documents: [String: Resolved] = [:]
    private var staged: [String: Resolved] = [:]
    private var scans: [String: Scan] = [:]
    private let sessionKey = Data((0..<LoomOverrideSigner.keyLength).map { _ in UInt8.random(in: 0...255) })
    private static let instancesLock = NSLock()
    private static var instances = LoomWeakSet<LoomUserPrelude>()

    public init() {
        let request = Array(#"{"worker":true}"#.utf8)
        worker = try? LoomBridgeObject(loom_prelude_cache_open(0, request, request.count, [], 0, [], 0).cache)
        Self.instancesLock.withLock { Self.instances.insert(self) }
    }

    static func purgeRetained() {
        for prelude in instancesLock.withLock({ instances.live }) {
            prelude.lock.withLock {
                prelude.ask("purge")
                prelude.documents.removeAll()
                prelude.scans.removeAll()
            }
        }
    }

    private func send(_ input: [UInt8], _ data: [UInt8] = []) -> LoomBridgeAnswer? {
        worker?.use { loom_prelude_cache_store($0, input, input.count, data, data.count) }
    }

    private func fields(_ answer: LoomBridgeAnswer?) -> Fields? {
        guard let bytes = try? answer?.bytes() else { return nil }
        return bytes.isEmpty ? [:] : (try? JSONSerialization.jsonObject(with: Data(bytes))) as? Fields
    }

    @discardableResult
    private func ask(_ op: String, _ values: Fields = [:], _ data: [UInt8] = []) -> Fields? {
        var request = values
        request["op"] = op
        return Self.input(request).flatMap { fields(send($0, data)) }
    }

    private func configure(_ host: Host, restoring user: Components? = nil) -> Bool {
        if lock.withLock({ self.host === host && host.configured }) { return true }
        let abi = host.abi(), directory = host.cacheDirectory(), resolver = host.resolver
        var request: Fields = ["v": Self.cacheVersion, "abi": abi, "trust": Int(resolver.documentTrust.rawValue), "sensitive": resolver.refusesSensitive]
        request["own"] = directory.map { ["path": $0.path, "abi": abi] }
        request["bundled"] = host.bundled.map { ["path": $0.folder.path, "abi": Self.bundledABI(build: $0.build)] }
        request["index"] = user.map { ["prelude": $0.key, "components": $0.url.path, "stale": restoresStaleLaunchIndex] }
        guard let input = Self.input(request), let worker else { return false }
        let ownKey = directory == nil ? [] : [UInt8](resolver.signer?.signingKey ?? sessionKey)
        let bundledKey = host.bundled == nil ? [] : [UInt8](Self.bundledSigner.signingKey ?? Data())
        return lock.withLock {
            guard self.host === host else { return false }
            if host.configured { return true }
            let opening = worker.use { loom_prelude_cache_open($0, input, input.count, ownKey, ownKey.count, bundledKey, bundledKey.count) }
            if opening.table.state == LOOM_BRIDGE_DONE { components = user?.url }
            host.configured = opening.cache.state == LOOM_BRIDGE_DONE
            return host.configured
        }
    }

    private static func input(_ request: [String: Any]) -> [UInt8]? {
        (try? JSONSerialization.data(withJSONObject: request)).map { [UInt8]($0) }
    }

    static func prefixFunctions(of bytes: [UInt8]) throws -> [String] {
        struct Reply: Decodable { let functions: [String]?; let error: String?; let offset: Int? }
        let request = Array(#"{"prefix":true}"#.utf8)
        let reply = try JSONDecoder().decode(Reply.self, from: Data(try loom_prelude_cache_store(0, request, request.count, bytes, bytes.count).bytes()))
        if let functions = reply.functions { return functions }
        throw DecodeError(message: reply.error ?? "invalid document", offset: reply.offset ?? 0)
    }

    private var stats: Fields { ask("stats") ?? [:] }

    public var compiles: Int { stats["compiles"] as? Int ?? 0 }
    public var sourceRequests: Int { stats["requests"] as? Int ?? 0 }
    public var counters: Counters { lock.withLock { counts } }
    public var isActive: Bool { lock.withLock { components != nil } }
    public var isInstalled: Bool { lock.withLock { host != nil } }
    public var isPrimed: Bool { stats["primed"] as? Bool == true }
    var retainedScreens: Int { stats["screens"] as? Int ?? 0 }
    var retainedDocuments: (count: Int, cost: Int) {
        let values = stats
        return (values["count"] as? Int ?? 0, values["cost"] as? Int ?? 0)
    }
    var childScanCount: Int { stats["scans"] as? Int ?? 0 }
    var stashedKeys: [String] { stats["stashed"] as? [String] ?? [] }
    var retainedCount: Int {
        get { stats["maxCount"] as? Int ?? 0 }
        set { ask("limits", ["maxCount": max(0, newValue)]) }
    }
    var retainedBytes: Int {
        get { stats["maxCost"] as? Int ?? 0 }
        set { ask("limits", ["maxCost": max(0, newValue)]) }
    }

    public func install(resolver: LoomScreenResolver, abi: @escaping @autoclosure () -> String, cacheDirectory: @escaping @autoclosure () -> URL?, servedKey: @escaping (String) -> String, screens: @escaping (@escaping ([Screen]?) -> Void) -> Void, warm: Bool = true, bundled: (folder: URL, build: String)? = nil) {
        var resolver = resolver
        resolver.preludeLookup = nil
        let installed = Host(resolver: resolver, abi: abi, cacheDirectory: cacheDirectory, servedKey: servedKey, screens: screens, bundled: bundled)
        lock.withLock { host = installed }
        if warm {
            refresh()
        } else if !isActive, let user = activeComponents(installed) {
            _ = configure(installed, restoring: user)
        }
    }

    private func skinComponents(_ skin: LoomScreenResolver.Skin) -> Components? {
        skin.preludeText.map { (skin.source, $0, $0.digest(after: "skin-v2\n"), skin) }
    }

    private func activeComponents(_ host: Host) -> Components? {
        if let components = host.resolver.userComponents() {
            let text = LoomPreludeText(components.prelude)
            return (components.url, text, text.digest(after: ""), nil)
        }
        return LoomScreenResolver.activeSkin?().flatMap(skinComponents)
    }

    public func waitUntilIdle(timeout: TimeInterval = 30) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while pending.wait(timeout: .now()) != .success {
            guard Date() < deadline else { return false }
            if Thread.isMainThread {
                RunLoop.current.run(until: Date().addingTimeInterval(0.01))
            } else {
                return pending.wait(timeout: .now() + timeout) == .success
            }
        }
        return true
    }

    public func status(id: String) -> Status {
        let (host, url) = lock.withLock { (self.host, components) }
        guard let host, let url, refusal(id: id, bundled: nil, resolver: host.resolver, source: url) == nil,
              let fields = ask("status", ["id": id, "served": host.servedKey(id)]) else { return .inactive }
        return Self.status(fields)
    }

    #if DEBUG
    fileprivate func lookupIssue(_ id: String, resolver: LoomScreenResolver, source: URL) -> (String, String)? {
        lock.withLock {
            guard let host, components == source else { return ("not warmed", "inactive skin prelude") }
            guard resolver.documentTrust == host.resolver.documentTrust, resolver.refusesSensitive == host.resolver.refusesSensitive else { return ("refusal", "resolver trust mismatch") }
            if ask("unchanged", ["id": id]) != nil { return ("unchanged", "same as bundled") }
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
        let (host, url) = lock.withLock {
            if components != nil { counts.lookups += 1 }
            return (self.host, components)
        }
        guard let host, let url else { return nil }
        guard resolver.documentTrust == host.resolver.documentTrust, resolver.refusesSensitive == host.resolver.refusesSensitive else { return nil }
        guard refusal(id: id, bundled: bundled, resolver: resolver, source: url) == nil else {
            refuse(id)
            prewarmChildren(of: bundled, opening: id)
            return nil
        }
        func select() -> Fields {
            let served = Array(host.servedKey(id).utf8)
            let same = lock.withLock { scans[id]?.document === bundled.identityToken }
            let input: [UInt8] = [same ? 2 : 1] + id.utf8
            return fields(send(input, served)) ?? ["state": "inactive"]
        }
        var selected = select()
        if selected["state"] as? String == "waiting", compileOpening(id, opening: opening) {
            selected = select()
            if selected["state"] as? String != "waiting" { late.remove(id) }
        }
        defer {
            if selected["scan"] as? Bool == true { prewarmChildren(of: bundled, opening: id) }
        }
        if selected["refresh"] as? Bool == true { refresh(ids: [id]) }
        if !selected.isEmpty {
            switch Self.status(selected) {
            case let .waiting(reason), let .fallback(reason): return (bundled, .userPreludeFallback(url, reason))
            case .inactive: return nil
            case .applied: if selected["key"] == nil { return nil }
            }
        }
        guard let memo = document(id, selected: selected) else {
            if ask("missing", ["id": id]) != nil { refresh(ids: [id]) }
            return (bundled, .userPreludeFallback(url, Self.missingReason))
        }
        let trust = resolver.documentTrust
        let active = skin(from: url)
        let refusesSensitive = resolver.refusesSensitive && active?.official != true
        let checksSkin = active != nil
        if let verdict = lock.withLock({ memo.verdict }), verdict.matches(bundled, trust: trust, refusesSensitive: refusesSensitive, checksSkin: checksSkin) {
            return verdict.problem.map { (bundled, .userPreludeFallback(url, $0)) } ?? (memo.document, .userPrelude(url))
        }
        lock.withLock { counts.contractChecks += 1 }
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
        lock.withLock { memo.verdict = verdict }
        return problem.map { (bundled, .userPreludeFallback(url, $0)) } ?? (document, .userPrelude(url))
    }

    func refuse(_ id: String) {
        lock.withLock {
            if components != nil, ask("refuse", ["id": id]) != nil { documents[id] = nil }
        }
    }

    private func compileOpening(_ id: String, opening: Bool) -> Bool {
        guard Thread.isMainThread, opening || openingDeadline != nil else { return false }
        let claim: (Work, Int)? = lock.withLock {
            guard let queued, let next = ask("opening", ["id": id]), next["pass"] as? Int == queued.pass,
                  let index = next["index"] as? Int else { return nil }
            openings.enter()
            return (queued, index)
        }
        guard let (work, index) = claim else { return false }
        let deadline = openingDeadline ?? .now() + openingBudget, done = DispatchSemaphore(value: 0)
        if openingDeadline == nil { DispatchQueue.main.async { self.openingDeadline = nil } }
        openingDeadline = deadline
        late.insert(id)
        Self.start("opening", priority: .userInteractive) { [self] in
            openers.wait()
            autoreleasepool { process(work, index, cancelled: { false }) }
            openers.signal()
            openings.leave()
            done.signal()
            DispatchQueue.main.async { if self.late.remove(id) != nil { self.deliver?([id]) } }
        }
        _ = done.wait(timeout: deadline)
        return true
    }

    private func document(_ id: String, selected: Fields? = nil, child: Bool = false, switching: Int? = nil) -> Resolved? {
        var request: Fields = ["id": id]
        request["switch"] = switching
        guard let info = selected ?? ask("document", request) else { return nil }
        let key = info["key"] as? String
        if switching == nil {
            let hit: Resolved? = lock.withLock {
                if let memo = staged[id], memo.key == key { return memo }
                guard info.isEmpty || info["retained"] as? Bool == true, let memo = documents[id], key == nil || memo.key == key else { return nil }
                return memo
            }
            if let hit { return hit }
        }
        guard let key else { return nil }
        let file = info["file"] as? Bool == true
        if selected != nil && file {
            lock.withLock {
                counts.reads += 1
                counts.verifications += 1
            }
        }
        request["op"] = "read"
        request["key"] = key
        guard let input = Self.input(request), let bytes = try? send(input)?.bytes() else { return nil }
        lock.withLock {
            if selected == nil { counts.prewarms += 1 } else { counts.decodes += 1 }
        }
        guard let document = try? Document(data: Data(bytes), limits: .bundled) else {
            if file { ask("broken", ["key": key]) }
            return nil
        }
        let memo = Resolved(key: key, document: document)
        guard switching == nil else { return memo }
        return lock.withLock {
            let retention = ask("keep", ["id": id, "key": key, "bytes": bytes.count, "child": child])
            for old in retention?["remove"] as? [String] ?? [] { documents[old] = nil }
            if retention?["keep"] as? Bool == true { documents[id] = memo }
            return documents[id]?.key == key ? documents[id] : memo
        }
    }

    private func prewarmChildren(of document: Document, opening id: String) {
        let wanted: [String] = lock.withLock {
            let children = ask("children", ["id": id, "names": document.screenNames])?["wanted"] as? [String] ?? []
            if children.isEmpty { scans[id] = Scan(document: document.identityToken) }
            return children
        }
        guard !wanted.isEmpty else { return }
        queue.async(group: pending) { [weak self] in
            guard let self else { return }
            for child in wanted {
                autoreleasepool { _ = self.document(child, child: true) }
                self.ask("finished", ["id": child])
            }
        }
    }

    private func clear(_ url: URL?) -> Fields {
        components = url
        queued = nil
        documents.removeAll()
        scans.removeAll()
        return ask("clear", ["notify": url == nil]) ?? [:]
    }

    public func componentsChanged() {
        guard let host = lock.withLock({ self.host }) else { return }
        let file = host.resolver.componentsURL.flatMap { FileManager.default.fileExists(atPath: $0.path) ? $0 : nil }
        let (wasActive, change) = lock.withLock { (components != nil, clear(file)) }
        if let user = activeComponents(host), let generation = change["index"] as? Int {
            lock.withLock {
                if ask("restore", ["key": user.key, "path": user.url.path, "generation": generation]) != nil { components = user.url }
            }
        }
        if wasActive && !isActive { relieveAllocator() }
        refresh()
    }

    private func selection(_ user: Components, _ host: Host?, ids: Set<String>? = nil) -> Fields {
        let open = ids ?? subscribedIDs?() ?? []
        return ["key": user.key, "path": user.url.path, "open": Dictionary(uniqueKeysWithValues: open.map { ($0, host?.servedKey($0) ?? "") })]
    }

    public func isPrepared(_ skin: LoomScreenResolver.Skin) -> Bool {
        guard let user = skinComponents(skin) else { return true }
        return ask("prepared", selection(user, lock.withLock { host })) != nil
    }

    public func prepareSwitch(_ skin: LoomScreenResolver.Skin, cancelled: @escaping () -> Bool, completion: @escaping (Bool) -> Void) {
        guard !cancelled() else { return }
        guard let host = lock.withLock({ self.host }), let user = skinComponents(skin), host.resolver.userComponents() == nil else {
            return DispatchQueue.main.async { completion(true) }
        }
        let open = subscribedIDs?() ?? []
        prepare(skin, within: nil, cancelled: cancelled) { [self] in
            guard !cancelled() else { return }
            guard let stage = ask("stage", selection(user, host, ids: open)), let serial = stage["index"] as? Int,
                  let names = stage["decode"] as? [String] else { return completion(false) }
            DispatchQueue.global(qos: .userInitiated).async { [self] in
                var decoded = [String: Resolved]()
                for id in names {
                    if cancelled() {
                        ask("cancel", ["pass": serial])
                        return
                    }
                    guard let memo = document(id, switching: serial) else {
                        ask("cancel", ["pass": serial, "broken": true])
                        return DispatchQueue.main.async { completion(false) }
                    }
                    decoded[id] = memo
                }
                DispatchQueue.main.async { [self, decoded] in
                    if cancelled() {
                        ask("cancel", ["pass": serial])
                        return
                    }
                    var latest = selection(user, host)
                    latest["pass"] = serial
                    guard ask("confirm", latest) != nil else {
                        return prepareSwitch(skin, cancelled: cancelled, completion: completion)
                    }
                    lock.withLock { staged = decoded }
                    completion(true)
                    lock.withLock {
                        staged.removeAll()
                        ask("unstage")
                    }
                }
            }
        }
    }

    public func prepare(_ skin: LoomScreenResolver.Skin, within timeout: TimeInterval?, priority: QualityOfService = .userInitiated, cancelled: @escaping () -> Bool = { false }, completion: @escaping () -> Void) {
        guard let host = lock.withLock({ self.host }), let user = skinComponents(skin), host.resolver.userComponents() == nil,
              configure(host), let pass = ask("prepare", selection(user, host))?["index"] as? Int else {
            return DispatchQueue.main.async(execute: completion)
        }
        let worker = DispatchQueue.global(qos: priority == .utility ? .utility : .userInitiated)
        let once = NSLock()
        var callback: (() -> Void)? = completion
        func finish() {
            if let call = once.withLock({ callback.take() }) { DispatchQueue.main.async(execute: call) }
        }
        if let timeout { worker.asyncAfter(deadline: .now() + timeout) { finish() } }
        pending.enter()
        host.screens { [weak self, pending] list in
            guard let self else {
                pending.leave()
                return finish()
            }
            worker.async {
                defer {
                    finish()
                    self.pending.leave()
                }
                guard let work = self.list(pass, list, user, host, open: []) else { return }
                _ = self.run(work, first: true, priority: priority, concurrency: self.maxPreparing, cancelled: cancelled)
                if let added = self.ask("merge", ["pass": pass])?["added"] as? [String], !added.isEmpty { self.deliver?(Set(added)) }
            }
        }
    }

    public func refresh(ids: Set<String>? = nil) {
        guard ids?.isEmpty != true else { return }
        let generation = ids == nil ? ask("refresh")?["index"] as? Int : nil
        pending.enter()
        queue.async { [weak self, pending] in
            guard let self else { return pending.leave() }
            self.begin(ids, generation: generation)
        }
    }

    private func begin(_ ids: Set<String>?, generation: Int?) {
        guard let host = lock.withLock({ self.host }) else { return pending.leave() }
        if let generation, ask("current", ["generation": generation]) == nil { return pending.leave() }
        guard let user = activeComponents(host) else {
            let previous = lock.withLock { clear(nil)["previous"] as? [String] ?? [] }
            if !previous.isEmpty {
                deliver?(Set(previous))
                relieveAllocator()
            }
            return pending.leave()
        }
        guard configure(host) else { return pending.leave() }
        var request: Fields = ["key": user.key, "path": user.url.path]
        request["ids"] = ids.map(Array.init)
        request["generation"] = generation
        let start = lock.withLock {
            let start = ask("begin", request)
            if start?["changed"] as? Bool == true {
                documents.removeAll()
                scans.removeAll()
                queued = nil
                components = user.url
            }
            return start
        }
        guard let pass = start?["index"] as? Int else { return pending.leave() }
        if let restored = start?["restored"] as? [String], !restored.isEmpty { deliver?(Set(restored)) }
        let started = Date()
        host.screens { [weak self, pending] list in
            guard let self else { return pending.leave() }
            self.queue.async {
                guard let work = self.list(pass, list, user, host, open: self.subscribedIDs?() ?? []) else { return self.pending.leave() }
                _ = self.run(work, first: true, priority: .utility, concurrency: self.maxConcurrent)
                self.advance(work, started: started)
            }
        }
    }

    private func list(_ pass: Int, _ screens: [Screen]?, _ user: Components, _ host: Host, open: Set<String>) -> Work? {
        guard let screens, let response = ask("list", ["pass": pass, "names": screens.map(\.id), "open": Array(open)]) else {
            ask("abandon", ["pass": pass])
            return nil
        }
        let work = Work(pass, screens, user, host)
        if response["full"] as? Bool == true { lock.withLock { queued = work } }
        return work
    }

    private func advance(_ work: Work, started: Date) {
        if run(work, first: false, priority: maxBackground > 1 ? .utility : .background, concurrency: maxBackground) {
            return queue.async { self.advance(work, started: started) }
        }
        defer { pending.leave() }
        lock.withLock {
            ask("close", ["pass": work.pass])
            if queued === work { queued = nil }
        }
        openings.wait()
        work.user.skin?.preludeText?.pack()
        work.user.skin?.protectedPreludeText?.pack()
        var request: Fields = ["pass": work.pass]
        request["skin"] = LoomScreenResolver.activeSkin?()?.source.path
        guard let result = ask("complete", request) else { return }
        if let retry = result["retry"] as? [String], !retry.isEmpty {
            pending.enter()
            queue.asyncAfter(deadline: .now() + retryDelay) { [weak self, pending] in
                guard let self else { return pending.leave() }
                self.begin(Set(retry), generation: nil)
            }
        }
        func total(_ name: String) -> Int { result[name] as? Int ?? 0 }
        onWarm?(Summary(screens: total("screens"), compiled: total("compiled"), cached: total("cached"), failed: total("failed"), skipped: total("skipped"), unaffected: total("unaffected"), seconds: Date().timeIntervalSince(started)))
        if result["relieve"] as? Bool == true { relieveAllocator() }
    }

    private func relieveAllocator() {
        DispatchQueue.main.async { LoomCaches.relieveAllocatorSoon(after: 1) }
    }

    private static func start(_ name: String, priority: QualityOfService, _ body: @escaping () -> Void) {
        let worker = Thread(block: body)
        worker.name = "loom.user-prelude." + name
        worker.stackSize = 16 << 20
        worker.qualityOfService = priority
        worker.start()
    }

    private func run(_ work: Work, first: Bool, priority: QualityOfService, concurrency: Int, cancelled: @escaping () -> Bool = { false }) -> Bool {
        let request: Fields = ["pass": work.pass, "first": first, "limit": max(1, concurrency)]
        guard let count = ask("batch", request)?["index"] as? Int, count > 0,
              let next = Self.input(["op": "next", "pass": work.pass, "first": first]) else { return false }
        let workers = DispatchGroup()
        for _ in 0..<count {
            workers.enter()
            Self.start("compile", priority: priority) { [self] in
                defer { workers.leave() }
                while !cancelled(), let index = fields(send(next))?["index"] as? Int {
                    autoreleasepool { process(work, index, cancelled: cancelled) }
                }
            }
        }
        workers.wait()
        return true
    }

    private func process(_ work: Work, _ index: Int, cancelled: () -> Bool) {
        let screen = work.list[index]
        let resolver = work.host.resolver, skin = work.user.skin
        let task: Fields = ["pass": work.pass, "item": index, "id": screen.id, "served": screen.servedKey]
        func publish(_ result: Fields?) {
            if result?["drop"] as? Bool == true {
                lock.withLock {
                    if let old = documents[screen.id], ask("retained", ["id": screen.id, "key": old.key]) == nil {
                        documents[screen.id] = nil
                    }
                }
            }
            guard result?["notify"] as? Bool == true else { return }
            if result?["prewarm"] as? Bool == true, document(screen.id) == nil, result?["repair"] as? Bool == true { return }
            deliver?([screen.id])
        }
        func fail(_ reason: String) {
            var request = task
            request["failure"] = reason
            publish(ask("failure", request))
        }
        var prelude = work.user.text, key = work.user.key
        guard LoomScreenResolver.isValidScreenId(screen.id) else { return publish(ask("skip", task)) }
        if let skin {
            guard resolver.skinRefusal(id: screen.id, bundled: nil, skin: skin) == nil,
                  let chosen = skin.preludeText(for: screen.id) else { return publish(ask("skip", task)) }
            if chosen.protected, chosen.text !== prelude {
                key = chosen.text.digest(after: "skin-protected\n" + key + "\n")
                prelude = chosen.text
            }
        } else if resolver.isLocked(screen.id) {
            return publish(ask("skip", task))
        }
        let modules: LoomModuleResolver? = screen.modules.map { base in
            { [self] path, importer in
                let module = try base(path, importer)
                guard ask("module", ["pass": work.pass, "item": index, "path": module.id], Array(module.text.utf8)) != nil else {
                    throw LoomCompilation.Failure(message: "module recording interrupted", transient: true)
                }
                return module
            }
        }
        repeat {
            guard let data = screen.source() else { return fail(Self.noSourceReason) }
            let source: String
            do { source = try LoomFile.source(data, fileName: screen.id + ".loom") } catch { return fail("\(error)") }
            if skin != nil, source.contains("sensitive"), LoomSourceCatalog.isSensitive(source) { return publish(ask("skip", task)) }
            let base = resolver.prelude
            var query = task
            query["folder"] = screen.folder
            query["prelude"] = key
            query["source"] = source.utf8.count
            query["compares"] = base != nil
            query["keepsSensitive"] = skin?.keepsSensitiveActions(screen.id) == true
            var found = ask("find", query, Array(source.utf8))
            if found?["changes"] as? Bool == true, let base {
                query["base"] = base.utf8.count
                found = ask("find", query, Array((source + base + work.text(prelude)).utf8))
            }
            guard found?["compile"] as? Bool == true else { return publish(found) }
            var result = task
            do {
                let libraries = Self.libraries(for: screen.id, skin: skin, resolver: resolver)
                let trust = resolver.documentTrust
                let bytes = try LoomCompilation.encoded(source, prelude: work.text(prelude), libraries: libraries, trust: trust, modules: modules, sourceID: screen.sourceID)
                let output = [UInt8](bytes)
                let functions = try Self.prefixFunctions(of: output)
                if let problem = libraries.violation(functionNames: functions, trust: trust) {
                    result["failure"] = problem
                } else if skin != nil, screen.page() == bytes {
                    result["unchanged"] = true
                } else {
                    return publish(ask("compiled", result, output))
                }
            } catch let failure as LoomCompilation.Failure where failure.transient {
                if ask("transient", task) != nil { continue }
                return
            } catch {
                result["failure"] = "\(error)"
            }
            return publish(ask("compiled", result))
        } while !cancelled()
    }
}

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
