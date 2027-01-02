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

    static func status(_ fields: [String: Any]) -> Status {
        switch fields["state"] as? String {
        case "waiting": return .waiting(waitingReason)
        case "unavailable": return .waiting(sourcesUnavailableReason)
        case "changed": return .waiting(changedReason)
        case "failure": return .fallback(fields["reason"] as? String ?? missingReason)
        case "served", "document": return .applied
        default: return .inactive
        }
    }
}
