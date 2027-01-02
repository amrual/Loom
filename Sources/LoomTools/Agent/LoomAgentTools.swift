import AppKit
import LoomCompiler
@_spi(LoomTools) import LoomUI
import LoomCore

public final class LoomAgentTools {
    public let host: LoomDirectoryHost
    let contracts: Set<String>

    public var previewSkins: (() -> [String: () throws -> LoomPreviewSkin])?
    public var previewContracts = LoomHostProfile.current.previewContracts
    public var recordingView: ((String) throws -> (any LoomPageView)?)?
    var recordings: [String: LoomRecording] = [:]

    public init(host: LoomDirectoryHost, contracts: Set<String> = LoomHostProfile.current.contractNames) {
        self.host = host
        self.contracts = contracts
    }

    func reviewChange(id: String, original: String, source: String, into report: inout [String: Any]) -> Bool {
        do {
            var review = try transaction(id, original, source)
            if var previews = review["previews"] as? [[String: Any]], !previews.isEmpty {
                report["changes"] = previews[0].removeValue(forKey: "changes")
                review["previews"] = previews
            }
            report["transaction"] = review
            return review["passed"] as? Bool == true
        } catch {
            report["transaction"] = ["passed": false, "failures": [String(describing: error)]] as [String: Any]
            return false
        }
    }

    func dispatch(_ name: String, _ args: [String: Any]) throws -> [String: Any] {
        switch name {
        case "loom_contract_test": return try contractTest(args)
        case "loom_previews": return try previews(args)
        case "loom_record_start", "loom_record_stop", "loom_replay", "loom_step":
            return try trace(name, id: screenId(["id": string(args, "screen")]), args: args)
        case "loom_budget":
            let id = try screenId(["id": string(args, "screen")])
            guard let source = host.source(of: id) else { throw LoomToolError("Screen unavailable") }
            let file = host.screenURL(id) ?? screenPlace(id)
            return try LoomDeveloperTools(trust: host.overrideTrust).runnerBudget(screen: file, source: source, registry: host.overrideLibraries, trust: host.overrideTrust, prelude: fullPrelude, context: { _ in self.host.context })
        case "loom_diff", "loom_tree", "loom_why", "loom_query", "loom_render":
            throw LoomToolError("A user document cannot open a direct page")
        case "loom_task":
            let id = try screenId(["id": string(args, "screen")])
            return try task(id, goal: string(args, "goal"), attempts: count(args, "budget") ?? 0, tokens: count(args, "tokens") ?? 4000, args: args)
        case "loom_ast":
            guard let edits = args["edits"] as? [[String: String]], edits.allSatisfy({ $0["op"] != nil }) else { throw LoomToolError("Expected structural operations") }
            return try dispatch("loom_edit_screen", args)
        case "loom_version":
            return host.versionReport() ?? ["tracked": false]
        case "loom_pending_changes":
            if let id = args["failed"] as? String, !id.isEmpty {
                try host.reconciler.markFailed(id: id, reason: (args["reason"] as? String) ?? "")
            }
            if let id = args["retry"] as? String, !id.isEmpty {
                try host.reconciler.retry(id: id)
            }
            return ["changes": try host.pendingChanges()]
        case "loom_demo":
            let id = try args["id"] == nil ? nil : screenId(args)
            guard let source = (args["source"] as? String) ?? id.flatMap({ host.source(of: $0) }) else { throw LoomToolError("pass source or id") }
            host.demo(source: source, title: (args["title"] as? String) ?? id ?? "Loom demo", id: id)
            return ["shown": true]
        default:
            return try change(name, args)
        }
    }
}
