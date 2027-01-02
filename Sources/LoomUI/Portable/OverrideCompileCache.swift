import Foundation
import LoomCore

public final class LoomOverrideCompileCache {
    private struct Entry {
        let source: Data
        let sourceID: String?
        let size: Int
        let prelude: String?
        let trust: LoomTrust
        let refusesSensitive: Bool
        let libraries: [String: LoomLibrary]
        let imports: [Import]?
        let result: Result<Document, Error>

        func hasAnswers(of modules: LoomModuleResolver?) -> Bool {
            guard let imports, let modules else { return imports == nil && modules == nil }
            return imports.allSatisfy { Import($0.path, from: $0.importer, in: modules).hasAnswer(of: $0) }
        }
    }

    private struct Import {
        let path: String
        let importer: String?
        let answer: Result<LoomModuleSource, Error>

        init(_ path: String, from importer: String?, in modules: LoomModuleResolver) {
            self.path = path
            self.importer = importer
            answer = Result { try modules(path, importer) }
        }

        var size: Int { (try? answer.get()).map { $0.text.utf8.count + ($0.bytes?.count ?? 0) } ?? 0 }

        func repeats(_ other: Import) -> Bool {
            LoomText.identical(path, other.path) && LoomOverrideCompileCache.same(importer, other.importer) && hasAnswer(of: other)
        }

        func hasAnswer(of other: Import) -> Bool {
            switch (answer, other.answer) {
            case let (.success(a), .success(b)): return LoomText.identical(a.id, b.id) && a.bytes == b.bytes && LoomText.identical(a.text, b.text)
            case let (.failure(a), .failure(b)): return Import.reason(a) == Import.reason(b)
            default: return false
            }
        }

        private static func reason(_ error: Error) -> String {
            (error as? CocoaError).map { "\($0.code.rawValue) \($0.filePath ?? "")" } ?? "\(error)"
        }
    }

    private static func same(_ a: String?, _ b: String?) -> Bool {
        guard let a, let b else { return a == nil && b == nil }
        return LoomText.identical(a, b)
    }

    static let maximumEntries = 128
    static let largestImports = 4 * LoomRuntimeLimits.sourceBytes

    private let lock = NSCondition()
    private var busy: Set<String> = []
    private var entries: [String: Entry] = [:]
    private var order: [String] = []
    private var sourceBytes = 0
    private var compileCount = 0

    public var compiles: Int {
        lock.lock()
        defer { lock.unlock() }
        return compileCount
    }

    public func document(id: String, source: Data, prelude: String?, trust: LoomTrust, refusesSensitive: Bool = false, libraries: [String: LoomLibrary] = [:],
                         sourceID: String? = nil, modules: LoomModuleResolver? = nil, compile: (LoomModuleResolver?) throws -> Document) throws -> Document {
        lock.lock()
        while busy.contains(id) { lock.wait() }
        busy.insert(id)
        let hit = entries[id]
        lock.unlock()
        defer {
            lock.lock()
            busy.remove(id)
            lock.broadcast()
            lock.unlock()
        }
        if let hit, hit.trust == trust, hit.refusesSensitive == refusesSensitive, Self.same(hit.prelude, prelude), Self.same(hit.sourceID, sourceID),
           hit.source == source, hit.libraries == libraries,
           hit.hasAnswers(of: modules) {
            return try hit.result.get()
        }
        var imports: [Import] = []
        let result = Result {
            try compile(modules.map { modules in
                { path, importer in
                    let next = Import(path, from: importer, in: modules)
                    if !imports.contains(where: next.repeats) { imports.append(next) }
                    return try next.answer.get()
                }
            })
        }
        let imported = imports.reduce(0) { $0 + $1.size }
        let size = source.count + (prelude?.utf8.count ?? 0) + imported
        lock.lock()
        compileCount += 1
        if let previous = entries.removeValue(forKey: id) {
            sourceBytes -= previous.size
            order.removeAll { $0 == id }
        }
        let limit = LoomRuntimeLimits.stateBytes
        let transient: Bool
        if case .failure(let failure as LoomCompilation.Failure) = result { transient = failure.transient } else { transient = false }
        if !transient, imported <= Self.largestImports, size <= limit {
            while order.count >= Self.maximumEntries || sourceBytes + size > limit {
                sourceBytes -= entries.removeValue(forKey: order.removeFirst())!.size
            }
            order.append(id)
            sourceBytes += size
            entries[id] = Entry(source: source, sourceID: sourceID, size: size, prelude: prelude, trust: trust, refusesSensitive: refusesSensitive,
                                libraries: libraries, imports: modules.map { _ in imports }, result: result)
        }
        lock.unlock()
        return try result.get()
    }
}
