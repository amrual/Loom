import Foundation
import LoomCompiler
import LoomCore
@_spi(LoomTools) import LoomUI

extension LoomAgentTools {
    public static var schemas: String {
        let topics = LoomDocs.hostTopics.map { [$0, LoomHostProfile.current.doc($0) ?? ""] }
        guard let raw = try? LoomToolRequest.run("toolSpecs", ["example": LoomHostProfile.current.tooling.exampleScreenID, "topics": topics]), let values = try? JSONSerialization.jsonObject(with: raw),
              let data = try? JSONSerialization.data(withJSONObject: values, options: [.prettyPrinted, .sortedKeys]) else { return "" }
        return String(decoding: data, as: UTF8.self)
    }

    public func callJSON(_ name: String, _ arguments: String) -> String {
        let args = LoomJSON.decodeUTF8(Data(arguments.utf8), maxBytes: 1 << 20, maxNodes: 32_768)?.json as? [String: Any]
        let result = args.map { call(name, $0) } ?? ["ok": false, "error": "arguments must be a JSON object"]
        let data = (try? JSONSerialization.data(withJSONObject: result, options: [.prettyPrinted, .sortedKeys])) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }

    public func call(_ name: String, _ args: [String: Any]) -> [String: Any] {
        do {
            var result = try dispatch(name, args)
            result["ok"] = true
            return result
        } catch {
            return ["ok": false, "error": "\(error)"]
        }
    }

    var fullPrelude: String {
        [host.prelude, host.components()].compactMap { $0 }.joined(separator: "\n")
    }

    func read(_ name: String, _ args: [String: Any]) throws -> [String: Any] {
        switch name {
        case "loom_docs":
            guard let topic = args["topic"] as? String, !topic.isEmpty else { return ["topics": LoomDocs.topics] }
            guard let text = LoomDocs.answer(topic, prelude: host.prelude, components: host.components(), host: host.vocabulary, libraries: host.libraries) else { throw LoomToolError("nothing named \(topic) in the docs; \"search \(topic)\" finds lines that mention it. Topics: \(LoomDocs.topics.joined(separator: ", ")); also a view, modifier or function name, \"<topic> <heading>\" or \"search <words>\"") }
            return ["text": text]
        case "loom_strings":
            let query = try string(args, "query")
            let found = host.strings(matching: query, limit: (args["limit"] as? Int) ?? 20)
            return ["strings": found.map { ["key": $0.key, "text": $0.value] }]
        case "loom_list_screens":
            return ["screens": host.screens().map { screen -> [String: Any] in
                var entry: [String: Any] = ["id": screen.id, "origin": screen.origin]
                if let importers = host.moduleImporters(of: screen.id) {
                    entry["kind"] = "module"
                    entry["importers"] = importers
                }
                return entry
            }]
        case "loom_read_screen":
            let id = try screenId(args)
            let draft = host.draft(of: id)
            guard let source = draft ?? host.source(of: id) else { throw LoomToolError("no screen \(id)") }
            let contract = host.bundledDocument(of: id)?.state.map { ["name": $0.name, "initial": $0.initial.json] } ?? []
            var out: [String: Any] = ["id": id, "source": source, "contract": contract]
            if draft != nil { out["draft"] = true }
            if let importers = host.moduleImporters(of: id) {
                out["kind"] = "module"
                out["importers"] = importers
            }
            return out
        case "loom_check":
            let id = try args["edits"] == nil ? args["id"] as? String : screenId(args)
            let current = id.flatMap { host.draft(of: $0) ?? host.source(of: $0) }
            let source = try args["edits"].map { try patched(id: id ?? "", $0) } ?? (args["source"] as? String ?? current) ?? string(args, "source")
            guard args["fix"] as? Bool == true, id.map({ host.moduleImporters(of: $0) == nil }) ?? true else { return try check(source, id: id) }
            let result = LoomCheckFix.repair(source, file: (id ?? "screen") + ".loom") { _ = try compile($0, id: id, useCurrentSource: false) }
            var out = try check(result.text, id: id)
            out.merge(["repaired": result.repaired.map(\.dictionary), "source": result.text,
                       "diff": LoomPortableAST.shortDiff(from: source, to: result.text, name: id ?? "screen")]) { _, new in new }
            return out
        case "loom_graph":
            let query = try string(args, "query")
            let screens = host.screens().map(\.id).filter { host.moduleImporters(of: $0) == nil }
            let offset = try count(args, "offset") ?? 0
            let limit = try min(40, count(args, "limit") ?? 40)
            struct Plan: Decodable {
                let forward: String?
                let batch: [String]
            }
            let plan = try JSONDecoder().decode(Plan.self, from: LoomToolRequest.run("graph", [
                "action": "plan", "query": query, "screens": screens, "offset": offset, "limit": limit, "batch": 32,
            ]))
            lazy var prelude = fullPrelude
            func encoded(_ id: String) throws -> [String: Any] {
                guard let source = host.source(of: id) else { throw LoomToolError("Missing " + id) }
                let doc = try compile(source, id: id, useCurrentSource: true, prelude: prelude)
                let calls = doc.symbols?.calls ?? []
                return [
                    "document": doc.encoded().base64EncodedString(),
                    "components": calls.filter { $0.kind == .component }.map(\.name),
                    "symbols": !calls.isEmpty,
                ]
            }
            var request: [String: Any] = ["query": query, "screens": screens, "contracts": Array(contracts), "offset": offset, "limit": limit]
            if let screen = plan.forward {
                request["entry"] = try encoded(screen)
            } else {
                request["entries"] = plan.batch.map { id -> [String: Any] in
                    var item: [String: Any] = ["id": id]
                    if let data = autoreleasepool(invoking: { try? encoded(id) }) { item.merge(data) { $1 } }
                    return item
                }
            }
            let reply = try LoomToolRequest.run("graph", request)
            guard let response = try JSONSerialization.jsonObject(with: reply) as? [String: Any] else { throw LoomToolError("invalid graph response") }
            return response
        default:
            throw try LoomToolError(String(decoding: LoomToolRequest.run("toolSpecs", ["unknown": name]), as: UTF8.self))
        }
    }

    func count(_ args: [String: Any], _ key: String) throws -> Int? {
        guard let value = args[key] else { return nil }
        guard let number = value as? NSNumber, number !== NSNumber(value: number.boolValue), number.doubleValue == number.doubleValue.rounded(),
              number.doubleValue >= 0, number.doubleValue <= 1_000_000 else { throw LoomToolError("\(key) must be a whole number") }
        return number.intValue
    }

    func screenId(_ args: [String: Any]) throws -> String {
        let id = try string(args, "id")
        guard LoomScreenResolver.isValidScreenId(id), host.screens().contains(where: { $0.id == id }) else { throw LoomToolError("unknown screen \(id); see loom_list_screens") }
        return id
    }

    func string(_ args: [String: Any], _ key: String) throws -> String {
        guard let v = args[key] as? String, !v.isEmpty else { throw LoomToolError("missing \(key)") }
        return v
    }

    func check(_ source: String, id: String?) throws -> [String: Any] {
        if let id, let problem = host.changeRefusal(id: id) { throw LoomToolError(problem) }
        let t0 = ProcessInfo.processInfo.systemUptime
        var out: [String: Any] = [:]
        if let id, let current = host.source(of: id) {
            let diff = LoomPortableAST.shortDiff(from: current, to: source, name: id)
            if !diff.isEmpty { out["diff"] = diff }
        }
        if let id, host.moduleImporters(of: id) != nil {
            out.merge(host.checkModule(id: id, source: source)) { _, new in new }
            out["compileMs"] = round((ProcessInfo.processInfo.systemUptime - t0) * 10000) / 10
            return out
        }
        do {
            let (doc, found) = try LoomCompilation.capturingWarnings { try compile(source, id: id, useCurrentSource: false) }
            out["findings"] = found.map { LoomCheckIssue($0, file: (id ?? "screen") + ".loom", severity: "warning").dictionary }
            out["compileMs"] = round((ProcessInfo.processInfo.systemUptime - t0) * 10000) / 10
            out["nodes"] = doc.nodes.count
            out["bytes"] = doc.encoded().count
            out["state"] = doc.state.map { $0.name }
            if let id = id {
                guard LoomScreenResolver.isValidScreenId(id), let bundled = host.bundledDocument(of: id) else { throw LoomToolError("no screen \(id)") }
                if let problem = LoomScreenResolver.contractViolation(doc, against: bundled) { out["contract"] = problem }
            }
            return out
        } catch let e as LoomCompilation.Failure {
            return out.merging(compileErrors(e, source: source)) { _, new in new }
        }
    }

    func compile(_ source: String, id: String?, useCurrentSource: Bool, prelude: String? = nil) throws -> Document {
        let modules = host.moduleContext(for: id, useCurrentSource: useCurrentSource)
        let libraries = host.overrideLibraries
        let trust = host.overrideTrust
        let result = try LoomCompilation.sourceMap(source, prelude: prelude ?? fullPrelude, libraries: libraries, trust: trust,
                                                   modules: modules.resolver, sourceID: modules.sourceID)
        var document = result.document
        if document.symbols == nil, !result.sourceMap.isEmpty {
            let symbols = LoomDebugSymbols()
            let locations = result.sourceMap.sorted { $0.value.lowerBound < $1.value.lowerBound }
            var line = 1, column = 1, offset = 0
            var units = source.utf16.makeIterator()
            for (node, range) in locations {
                while offset < range.lowerBound, let unit = units.next() {
                    if unit == 10 { line += 1; column = 1 } else { column += 1 }
                    offset += 1
                }
                symbols.nodeSites[node] = LoomSourceSite(file: nil, line: line, column: column)
            }
            document.symbols = symbols
        }
        if let problem = libraries.violation(document, trust: trust) {
            throw LoomCompilation.Failure(message: problem, line: Self.firstLine(mentioning: problem, in: source), column: 1)
        }
        return document
    }

    func compileErrors(_ failure: LoomCompilation.Failure, source: String? = nil) -> [String: Any] {
        ["errors": [Self.errorEntry(failure, message: failure.message, source: source)]]
    }

    static func errorEntry(_ failure: LoomCompilation.Failure, message: String, source: String?) -> [String: Any] {
        var error: [String: Any] = ["line": failure.line, "column": failure.column, "message": message]
        if let source, failure.line > 0 {
            let lines = source.split(omittingEmptySubsequences: false) { $0 == "\n" || $0 == "\r\n" }
            if failure.line <= lines.count { error["text"] = String(lines[failure.line - 1].prefix(200)) }
        }
        return error
    }

    static func firstLine(mentioning problem: String, in source: String) -> Int {
        guard let name = problem.split(separator: " ").first.map(String.init), name.contains(".") else { return 0 }
        let lines = source.split(omittingEmptySubsequences: false) { $0 == "\n" || $0 == "\r\n" }
        guard let index = lines.firstIndex(where: { $0.contains(name) }) else { return 0 }
        return index + 1
    }

    func patched(id: String, _ value: Any?) throws -> String {
        guard let base = host.draft(of: id) ?? host.source(of: id) else { throw LoomToolError("no screen \(id)") }
        guard let edits = value as? [[String: Any]], !edits.isEmpty else { throw LoomToolError("edits is a list of {\"old\": text, \"new\": text}") }
        return try LoomPortableAST.apply(edits, to: base)
    }
}
