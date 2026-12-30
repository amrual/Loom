import Foundation
import LoomCompiler
import LoomCore
@_spi(LoomTools) import LoomUI

public protocol LoomReadingHost: AnyObject {
    var context: LoomUIContext { get }
    var prelude: String? { get }
    var vocabulary: LoomDocs.HostVocabulary { get }
    func screens() -> [(id: String, origin: String)]
    func source(of id: String) -> String?
    func bundledDocument(of id: String) -> Document?
    func moduleContext(for id: String?, useCurrentSource: Bool) -> (resolver: LoomModuleResolver?, sourceID: String?)
    func components() -> String
    func strings(matching query: String, limit: Int) -> [(key: String, value: String)]
    var libraries: LoomLibraries { get }
    var overrideLibraries: LoomLibraries { get }
    var overrideTrust: LoomTrust { get }
    func changeRefusal(id: String) -> String?
    func draft(of id: String) -> String?
    func moduleImporters(of id: String) -> [String]?
    func checkModule(id: String, source: String) -> [String: Any]
}

extension LoomReadingHost {
    public var libraries: LoomLibraries { context.libraries }
    public var overrideLibraries: LoomLibraries { libraries.refusingSensitive() }
    public var overrideTrust: LoomTrust { .user }
    public func changeRefusal(id: String) -> String? { nil }
    public func draft(of id: String) -> String? { nil }
    public func moduleContext(for id: String?, useCurrentSource: Bool) -> (resolver: LoomModuleResolver?, sourceID: String?) { (nil, nil) }
    public func moduleImporters(of id: String) -> [String]? { nil }
    public func checkModule(id: String, source: String) -> [String: Any] { ["errors": [["line": 0, "column": 0, "message": "this host can't change modules"]]] }
}

public struct LoomToolSpec {
    public let name: String
    public let description: String
    public let parameters: [(name: String, type: String, description: String)]
    public let required: [String]

    final class Catalog {
        private struct Entry: Decodable {
            let name, description: String
            let parameters: [[String]]
            let required: [String]
        }

        private let scope: String
        private let lock = NSLock()
        private var cached: (String, [[String]], [LoomToolSpec])?

        init(_ scope: String) { self.scope = scope }

        private var topics: [[String]] {
            LoomDocs.hostTopics.map { [$0, LoomHostProfile.current.doc($0) ?? ""] }
        }

        func data(schemas: Bool, topics: [[String]]? = nil) throws -> Data {
            try LoomToolRequest.run("toolSpecs", ["scope": scope, "example": LoomHostProfile.current.tooling.exampleScreenID,
                                                  "topics": topics ?? self.topics, "schemas": schemas])
        }

        var bound: [LoomToolSpec] {
            let example = LoomHostProfile.current.tooling.exampleScreenID
            let topics = self.topics
            lock.lock()
            defer { lock.unlock() }
            if let cached, cached.0 == example, cached.1 == topics { return cached.2 }
            do {
                let entries = try JSONDecoder().decode([Entry].self, from: data(schemas: false, topics: topics))
                guard entries.allSatisfy({ $0.parameters.allSatisfy { $0.count == 3 } }) else { throw LoomToolError("Malformed tool catalog") }
                let tools = entries.map { entry in
                    LoomToolSpec(name: entry.name, description: entry.description, parameters: entry.parameters.map { ($0[0], $0[1], $0[2]) }, required: entry.required)
                }
                cached = (example, topics, tools)
                return tools
            } catch {
                preconditionFailure("Invalid embedded tool catalog: \(error)")
            }
        }
    }
}

public class LoomReadingTools {
    private let host: LoomReadingHost
    let contracts: Set<String>

    init(reading host: LoomReadingHost, contracts: Set<String> = LoomHostProfile.current.contractNames) {
        self.host = host
        self.contracts = contracts
    }

    private static let reading = LoomToolSpec.Catalog("reading")
    class var catalog: LoomToolSpec.Catalog { reading }
    public class var specs: [LoomToolSpec] { catalog.bound }

    public class var schemas: String {
        guard let raw = try? catalog.data(schemas: true), let values = try? JSONSerialization.jsonObject(with: raw),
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

    func dispatch(_ name: String, _ args: [String: Any]) throws -> [String: Any] {
        switch name {
        case "loom_docs":
            guard let topic = args["topic"] as? String, !topic.isEmpty else { return ["topics": LoomDocs.topics] }
            guard let text = Self.docsText(topic, host: host) else { throw LoomToolError("nothing named \(topic) in the docs; \"search \(topic)\" finds lines that mention it. Topics: \(LoomDocs.topics.joined(separator: ", ")); also a view, modifier or function name, \"<topic> <heading>\" or \"search <words>\"") }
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
            lazy var prelude = fullPrelude
            return try LoomProjectGraph.slice(query, screens: screens, contracts: contracts, offset: count(args, "offset") ?? 0,
                                              limit: min(40, count(args, "limit") ?? 40), batch: 32) { id in
                guard let source = host.source(of: id) else { throw LoomToolError("Missing " + id) }
                return try compile(source, id: id, useCurrentSource: true, prelude: prelude)
            }
        default:
            throw LoomToolError("unknown tool \(name); tools: \(type(of: self).specs.map { $0.name }.joined(separator: ", "))")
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

    static func docsText(_ topic: String, host: LoomReadingHost) -> String? {
        LoomDocs.answer(topic, prelude: host.prelude, components: host.components(), host: host.vocabulary, libraries: host.libraries)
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
            throw LoomCompilation.Failure(message: problem, line: LoomReadingTools.firstLine(mentioning: problem, in: source), column: 1)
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
