import Foundation
import LoomCore

public struct LoomOverrideVersioning {
    public var flavour: String
    public var build: String
    public var abi: String
    public var revision: () -> Int64
    public var screen: (String) -> String

    public init(flavour: String, build: String, abi: String, revision: @escaping () -> Int64 = { 0 }, screen: @escaping (String) -> String = { _ in "" }) {
        self.flavour = flavour
        self.build = build
        self.abi = abi
        self.revision = revision
        self.screen = screen
    }

    public func base(id: String) -> [String: Any] {
        ["flavour": flavour, "build": build, "revision": NSNumber(value: revision()), "abi": abi, "screen": screen(id)]
    }
}

public struct LoomOverrideRecord {
    public enum State: String {
        case current
        case reapplied
        case pending
        case failed

        public var isActive: Bool { self == .current || self == .reapplied }
    }

    public let json: [String: Any]
    public let report: [String: Any]
    public let state: State

    init?(_ answer: [String: Any]) {
        guard let json = answer["record"] as? [String: Any], let report = answer["report"] as? [String: Any],
              let state = (json["state"] as? String).flatMap(State.init) else { return nil }
        self.json = json
        self.report = report
        self.state = state
    }

    public var id: String { text("id") }
    public var request: String { text("request") }
    public var reason: String { text("reason") }
    public var redoRequested: Date? { (json["redoRequested"] as? NSNumber).map { Date(timeIntervalSince1970: $0.doubleValue) } }

    private func text(_ field: String) -> String { json[field] as? String ?? "" }

    public static func sha256(_ data: Data) -> String {
        LoomSHA256.digest(Array(data)).map { String(format: "%02x", $0) }.joined()
    }

    public static func sha256(_ text: String) -> String {
        sha256(Data(text.utf8))
    }
}
