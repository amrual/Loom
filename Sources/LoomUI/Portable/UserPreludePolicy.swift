import Foundation
import LoomCore

extension LoomUserPrelude {
    public struct Screen {
        public let id: String
        public let servedKey: String
        public let sourceID: String?
        public let modules: LoomModuleResolver?
        public let page, source: () -> Data?

        public init(id: String, servedKey: String = "", sourceID: String? = nil, modules: LoomModuleResolver? = nil, page: @escaping () -> Data? = { nil }, source: @escaping () -> Data?) {
            self.id = id
            self.servedKey = servedKey
            self.sourceID = sourceID
            self.modules = modules
            (self.page, self.source) = (page, source)
        }

        var folder: String { sourceID.map { ($0 as NSString).deletingLastPathComponent + "/" } ?? "" }
    }

    public enum Status: Equatable {
        case inactive
        case waiting(String)
        case applied
        case fallback(String)
    }

    public struct Summary: Equatable {
        public let screens: Int
        public let compiled: Int
        public let cached: Int
        public let failed: Int
        public let skipped: Int
        public let unaffected: Int
        public let seconds: Double
    }

    public struct Counters: Equatable {
        public var lookups: Int = 0
        public var reads: Int = 0
        public var verifications: Int = 0
        public var decodes: Int = 0
        public var contractChecks: Int = 0
        public var prewarms: Int = 0
    }

    public static let waitingReason = "the user prelude hasn't compiled this screen yet"
    public static let changedReason = "the screen changed, so it is compiling again with the user prelude"
    public static let sourcesUnavailableReason = "the screen sources aren't available yet"
    public static let noSourceReason = "this screen has no source to compile"
    public static let missingReason = "the compiled copy is missing or was changed, so it is compiling again"
    static let cacheVersion = 3

    enum Compiled: Equatable {
        case memory(Data)
        case file
        case failure(String)
        case served

        var hasDocument: Bool { self == .file || isMemory }

        var isMemory: Bool {
            if case .memory = self { return true }
            return false
        }
    }

    struct Entry: Equatable {
        let servedKey: String
        let key: String
        let compiled: Compiled

        var fields: [String] {
            switch compiled {
            case .memory: return ["memory", servedKey, key]
            case .file: return ["file", servedKey, key]
            case .served: return ["served", servedKey, key]
            case let .failure(reason): return ["failure", servedKey, key, reason]
            }
        }

        init(servedKey: String, key: String, compiled: Compiled) {
            (self.servedKey, self.key, self.compiled) = (servedKey, key, compiled)
        }

        init?(fields: [String]) {
            guard fields.count >= 3 else { return nil }
            switch fields[0] {
            case "file": compiled = .file
            case "served": compiled = .served
            case "failure" where fields.count == 4: compiled = .failure(fields[3])
            default: return nil
            }
            (servedKey, key) = (fields[1], fields[2])
        }
    }

    struct StoredTable: Decodable {
        let entries: [String: [String]]
        let ineligible: Set<String>
    }

    struct Table {
        let key: String
        let url: URL
        var entries: [String: Entry]
        var ineligible: Set<String>

        mutating func record(_ id: String, _ entry: Entry?) {
            entries[id] = entry
            if entry == nil { ineligible.insert(id) } else { ineligible.remove(id) }
        }

        func missing(_ open: Set<String>, servedKey: (String) -> String?) -> Set<String> {
            return open.filter { id in
                guard let entry = entries[id] else { return !ineligible.contains(id) }
                return entry.servedKey != servedKey(id)
            }
        }
    }

    enum Outcome {
        case compiled
        case cached
        case failed
        case skipped
        case unaffected
        case transient(String)
        case stale
    }

    final class Tally {
        private let lock = NSLock()
        private(set) var compiled = 0
        private(set) var cached = 0
        private(set) var failed = 0
        private(set) var skipped = 0
        private(set) var unaffected = 0
        private(set) var transient: Set<String> = []

        func add(_ outcome: Outcome) {
            lock.lock()
            defer { lock.unlock() }
            switch outcome {
            case .compiled: compiled += 1
            case .cached: cached += 1
            case .failed: failed += 1
            case .skipped: skipped += 1
            case .unaffected: unaffected += 1
            case let .transient(id): transient.insert(id)
            case .stale: break
            }
        }
    }

    enum Use: Equatable {
        case open
        case prewarm(evicting: Bool)

        var isPrewarm: Bool { self != .open }
    }

    static func status(_ entry: Entry?, unavailable: Bool, servedKey: @autoclosure () -> String) -> Status {
        guard let entry else { return .waiting(unavailable ? Self.sourcesUnavailableReason : Self.waitingReason) }
        guard entry.servedKey == servedKey() else { return .waiting(Self.changedReason) }
        if case let .failure(reason) = entry.compiled { return .fallback(reason) }
        return .applied
    }
}
