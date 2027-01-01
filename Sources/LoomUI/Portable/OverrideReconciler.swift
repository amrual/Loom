import Foundation
import LoomCore

public final class LoomOverrideReconciler {
    public static let sourceUnavailable = "the new screen's source is not available yet"

    public let resolver: LoomScreenResolver
    public var baseSource: (String) -> String?
    public var bundledDocument: (String) -> Document?

    public init(resolver: LoomScreenResolver, baseSource: @escaping (String) -> String?, bundledDocument: @escaping (String) -> Document?) {
        self.resolver = resolver
        self.baseSource = baseSource
        self.bundledDocument = bundledDocument
    }

    public func overrideIDs() -> [String] {
        (try? resolver.edit("ids", id: LoomOverrideHistory.componentsID, signs: false))?["ids"] as? [String] ?? []
    }

    public func needsWork(id: String) -> Bool {
        resolver.tracksVersions && (try? resolver.edit("stale", id: id, signs: resolver.requireSignatures))?["stale"] as? Bool == true
    }

    public func staleIDs(_ ids: Set<String>? = nil) -> [String] {
        overrideIDs().filter { (ids?.contains($0) ?? true) && needsWork(id: $0) }
    }

    @discardableResult
    public func reconcile(ids: Set<String>? = nil) -> [String: String] {
        var outcomes: [String: String] = [:]
        for id in overrideIDs() where ids?.contains(id) ?? true {
            outcomes[id] = reconcile(id: id)
        }
        return outcomes
    }

    public func reconcile(id: String) -> String {
        do {
            let base = baseSource(id), bundled = bundledDocument(id)
            let screen: [String: Any?] = ["base source": base, "exists": bundled != nil || resolver.isModule(id)]
            var answer = try resolver.edit("follow", id: id, screen)
            if let candidate = answer["candidate"] as? String {
                let problem = bundled.map { resolver.validate(id: id, source: candidate, bundled: $0) } ?? resolver.validateModule(id: id, source: candidate)
                let checked: [String: Any?] = ["checked": answer["checked"], "from": answer["from"], "problem": problem]
                answer = try resolver.edit("follow", id: id, screen.merging(checked) { $1 })
            }
            return ["outcome", "reason"].compactMap { answer[$0] as? String }.joined(separator: ": ")
        } catch { return "skipped: \(error)" }
    }

    public func records() -> [LoomOverrideRecord] {
        let answer = try? resolver.edit("records", id: LoomOverrideHistory.componentsID, signs: resolver.requireSignatures)
        return (answer?["records"] as? [[String: Any]] ?? []).compactMap(LoomOverrideRecord.init)
    }

    public func pending() -> [LoomOverrideRecord] {
        records().filter { $0.state == .pending }
    }

    public func markRedoRequested(id: String) { _ = try? resolver.edit("requested", id: id) }

    public func markFailed(id: String, reason: String) throws { _ = try resolver.edit("failed", id: id, ["reason": reason]) }

    public func retry(id: String) throws { _ = try resolver.edit("waiting", id: id) }
}
