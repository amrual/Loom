import Foundation
import LoomCore

public struct LoomServedSource: Equatable {
    public let id: String
    public let text: String
    public let url: URL
}

public final class LoomSourceCatalog {
    public typealias Validate = (URL, Data) throws -> Void

    static let maxDepth = 32

    private let lock = NSLock()
    private var screens: [String: URL] = [:]
    private var modules: [String: URL] = [:]
    private var imports: [String: [String]] = [:]
    private var reverse: [String: [String]]?
    private var lockReasons: [String: String]?
    private var unread: Set<String> = []
    private var check: Validate?
    private var version = 0
    private static let lockedScreenLock = NSLock()
    private static var lockedScreenStorage: ((String) -> Bool)?

    public static var lockedScreen: ((String) -> Bool)? {
        get {
            lockedScreenLock.lock()
            defer { lockedScreenLock.unlock() }
            return lockedScreenStorage
        }
        set {
            lockedScreenLock.lock()
            lockedScreenStorage = newValue
            lockedScreenLock.unlock()
        }
    }

    public init() {}

    public var generation: Int {
        lock.lock()
        defer { lock.unlock() }
        return version
    }

    public func update(screens next: [String: URL], validate: Validate? = nil) {
        var found: [String: URL] = [:]
        var ambiguous: Set<String> = []
        let folders = Set(next.values.map { $0.deletingLastPathComponent().standardizedFile })
        for folder in folders {
            let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
            for name in names where name.hasSuffix(".loom") && !name.hasPrefix(".") && !name.hasSuffix(".default.loom") && !name.hasSuffix(".test.loom") && !name.hasSuffix(".mock.loom") {
                let id = String(name.dropLast(".loom".count))
                guard next[id] == nil, LoomScreenID.isValid(id) else { continue }
                if found[id] != nil {
                    ambiguous.insert(id)
                }
                found[id] = folder.appendingPathComponent(name)
            }
        }
        for id in ambiguous {
            found[id] = nil
        }
        lock.lock()
        if screens != next || modules != found {
            screens = next
            modules = found
            imports = [:]
            reverse = nil
            lockReasons = nil
            unread = []
            version += 1
        }
        check = validate
        lock.unlock()
    }

    public var moduleIDs: [String] {
        lock.lock()
        defer { lock.unlock() }
        return modules.keys.sorted()
    }

    public var hasModules: Bool {
        lock.lock()
        defer { lock.unlock() }
        return !modules.isEmpty
    }

    public func isModule(_ id: String) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return modules[id] != nil
    }

    public func url(of id: String) -> URL? {
        lock.lock()
        defer { lock.unlock() }
        return screens[id] ?? modules[id]
    }

    public var validate: Validate? {
        lock.lock()
        defer { lock.unlock() }
        return check
    }

    public func source(of id: String) -> LoomServedSource? {
        guard let url = url(of: id) else { return nil }
        let file = url.resolvedFile
        guard let info = try? file.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]), info.isRegularFile == true,
              let size = info.fileSize, size <= LoomRuntimeLimits.sourceBytes, let data = try? Data(contentsOf: file) else { return nil }
        if let validate {
            guard (try? validate(file, data)) != nil else { return nil }
        }
        guard let text = String(data: data, encoding: .utf8) else { return nil }
        return LoomServedSource(id: id, text: text, url: file)
    }

    private func directImports(of id: String) -> [String]? {
        lock.lock()
        let started = version
        if let cached = imports[id] {
            lock.unlock()
            return cached
        }
        lock.unlock()
        guard let served = source(of: id) else {
            lock.lock()
            if version == started, screens[id] != nil || modules[id] != nil { unread.insert(id) }
            lock.unlock()
            return []
        }
        let found = LoomCompilation.mayImportModules(served.text) ? (try? LoomScreenResolver.answer(["op": "imports", "source": served.text]))?["imports"] as? [String] : []
        let known = found?.filter(isModule)
        lock.lock()
        if version == started {
            imports[id] = known
            if known == nil { unread.insert(id) }
        }
        lock.unlock()
        return known
    }

    public func closure(of id: String) -> Set<String> {
        var seen: Set<String> = []
        guard var queue = directImports(of: id) else { return Set(moduleIDs) }
        var steps = 0
        while !queue.isEmpty, steps < LoomSourceCatalog.maxDepth * 8 {
            steps += 1
            let next = queue.removeFirst()
            guard seen.insert(next).inserted else { continue }
            guard let found = directImports(of: next) else { return Set(moduleIDs) }
            queue.append(contentsOf: found)
        }
        return seen
    }

    public func importers() -> [String: [String]] {
        lock.lock()
        let missing = unread
        lock.unlock()
        let arrived = missing.contains { source(of: $0) != nil }
        lock.lock()
        if arrived {
            reverse = nil
            lockReasons = nil
            unread = []
            version += 1
        }
        if let reverse {
            lock.unlock()
            return reverse
        }
        let ids = screens.keys.sorted()
        let started = version
        lock.unlock()
        var built: [String: [String]] = [:]
        for screen in ids {
            for module in closure(of: screen) {
                built[module, default: []].append(screen)
            }
        }
        lock.lock()
        if version == started { reverse = built }
        lock.unlock()
        return built
    }

    public func importers(of module: String) -> [String] {
        importers()[module] ?? []
    }

    public func lockReason(of module: String) -> String? {
        let table = importers()
        lock.lock()
        let started = version
        if let cached = lockReasons {
            lock.unlock()
            return cached[module]
        }
        lock.unlock()
        let lockedScreen = LoomSourceCatalog.lockedScreen
        var reasons: [String: String] = [:]
        var sensitive: [String: Bool] = [:]
        var missing: Set<String> = []
        for (id, screens) in table {
            for screen in screens {
                if lockedScreen?(screen) == true {
                    reasons[id] = "\(id) is part of \(screen), a locked screen, and can't be changed"
                    break
                }
                if sensitive[screen] == nil {
                    let served = source(of: screen)
                    let answer = served.flatMap { LoomSourceCatalog.isSensitive($0.text) }
                    if answer == nil { missing.insert(screen) }
                    sensitive[screen] = answer ?? (served != nil)
                }
                if sensitive[screen] == true {
                    reasons[id] = "\(id) is part of \(screen), a sensitive screen, and can't be changed"
                    break
                }
            }
        }
        lock.lock()
        if reverse == table, version == started {
            lockReasons = reasons
            unread.formUnion(missing)
        }
        lock.unlock()
        return reasons[module]
    }

    static func isSensitive(_ source: String) -> Bool? {
        guard source.contains("sensitive") else { return false }
        return (try? LoomScreenResolver.answer(["op": "sensitive", "source": source]))?["sensitive"] as? Bool
    }
}


extension LoomSourceCatalog {
    public static func moduleDependents(_ ids: Set<String>, among screens: Set<String>, catalog: LoomSourceCatalog?) -> Set<String> {
        guard let catalog else { return [] }
        let modules = ids.filter { catalog.isModule($0) }
        guard !modules.isEmpty else { return [] }
        return Set(screens.filter { !catalog.closure(of: $0).isDisjoint(with: modules) })
    }
}
