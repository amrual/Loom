import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

package struct CompilerReply: Decodable {
    package let fixtureError: String?
    struct Diagnostic: Decodable {
        struct Edit: Decodable { let offset: Int, old: String, new: String }
        let message: String, line: Int, column: Int, file: String?, strict: Bool
        let edits: [Edit]?

        var error: CompileError {
            let fix = edits.map { LoomSourceFix($0.map { .init(offset: $0.offset, old: $0.old, new: $0.new) }) }
            return CompileError(message: message, line: line, column: column, file: file, strict: strict, fix: fix)
        }
    }

    struct Symbols: Decodable {
        let calls: [LoomSymbol], exprs: [Int32: LoomSymbol], nodeSites: [Int32: LoomSourceSite], nodeCalls: [Int32: Int32]
        let functions: [String: [Int]]
        func decoded() throws -> LoomDebugSymbols {
            let result = LoomDebugSymbols()
            (result.calls, result.exprs, result.nodeSites, result.nodeCalls) = (calls, exprs, nodeSites, nodeCalls)
            result.documentFunctions = try functions.mapValues { pair in
                guard pair.count == 2, let index = Int32(exactly: pair[0]) else { throw LoomBridgeError.failed }
                return index == -2 ? .higherOrder : index == -1 ? .action(async: pair[1] != 0) : .pure(index: index, arity: pair[1])
            }
            return result
        }
    }

    let composition: LoomSkinComposition?
    let failure: Diagnostic?, warnings: [Diagnostic]?, sections: [[String]]?, result: Bool?, spent: Int
    let symbols: Symbols?, map: [Int32: Range<Int>]?
    let text: String?, bindings: [String]?
    var document: Data?

    static let librariesLock = NSLock()
    static var packedLibraries: [(libraries: [String: LoomLibrary], refusesSensitive: Bool, data: Data)] = []

    static func packed(_ registry: LoomLibraries) throws -> Data {
        try librariesLock.withLock {
            if let kept = packedLibraries.first(where: { $0.refusesSensitive == registry.refusesSensitive && $0.libraries == registry.libraries }) { return kept.data }
            let data = try JSONSerialization.data(withJSONObject: LoomCompiler.declarations(registry))
            packedLibraries = packedLibraries.suffix(3) + [(registry.libraries, registry.refusesSensitive, data)]
            return data
        }
    }

    static func text(_ input: [String: Any]) throws -> String {
        guard let value = try request(input).text else { throw LoomBridgeError.failed }
        return value
    }

    package static func request(_ input: [String: Any], fixture: ((String, [Value]) throws -> Value)? = nil) throws -> Self {
        let data = try JSONSerialization.data(withJSONObject: input)
        guard let fixture else { return try request(data) }
        var failure: Error?
        let reply = try request(data, fixture: { bytes in
            guard case let .list(args)? = LoomJSON.decodeUTF8(Data(bytes), maxBytes: 1 << 24, maxNodes: 1 << 20, maxDepth: 48, strict: true),
                  case let .string(name)? = args.first else { return nil }
            do { return try LoomJSON.fixtureReply(fixture(name, Array(args.dropFirst()))) }
            catch { failure = error; return nil }
        })
        if reply.result == nil, let failure { throw failure }
        guard reply.result == true || reply.fixtureError != nil else { throw LoomBridgeError.failed }
        return reply
    }

    static func request(_ request: Data, fixture: (([UInt8]) -> [UInt8]?)? = nil, modules: LoomModuleResolver? = nil, resources: ((String) -> String?)? = nil, warnings: ((CompileError) -> Void)? = nil, spent: (Int) -> Void = { _ in }) throws -> Self {
        let packet = try run(Array(request), fixture: fixture, modules: modules, resources: resources).bytes()
        guard let split = packet.firstIndex(of: 10) else { throw LoomBridgeError.failed }
        var reply = try JSONDecoder().decode(Self.self, from: Data(packet[..<split]))
        spent(reply.spent)
        if let warnings { reply.warnings?.forEach { warnings($0.error) } }
        if let failure = reply.failure { throw failure.error }
        reply.document = Data(packet[(split + 1)...])
        return reply
    }

    static func run(_ request: [UInt8], fixture: (([UInt8]) -> [UInt8]?)? = nil, modules: LoomModuleResolver? = nil, resources: ((String) -> String?)? = nil) -> LoomBridgeAnswer {
        let resolve: (UInt32, [UInt8]) -> [UInt8]? = { kind, bytes in
            if kind == 0 { return request }
            if kind == 3 { return fixture?(bytes) }
            if kind == 2 { return resources?(String(decoding: bytes, as: UTF8.self)).map { Array($0.utf8) } }
            guard kind == 1, let query = try? JSONSerialization.jsonObject(with: Data(bytes)) as? [String: Any], let path = query["path"] as? String else { return nil }
            do {
                let module = try LoomBuiltinModules.source(path) ?? (modules ?? LoomBuiltinModules.noFiles)(path, query["importer"] as? String)
                let header = Array(try JSONEncoder().encode(["id": module.id, "text": module.text]))
                if let bytes = module.bytes { return header + [10] + bytes }
                return header
            } catch { return try? Array(JSONEncoder().encode(["error": String(describing: error)])) }
        }
        return LoomCompilerCall.run(resolve)
    }
}

extension LoomCompiler {
    public static func isModuleSource(_ source: String) -> Bool {
        (try? CompilerReply.request(["operation": "isModule", "source": source]).result) == true
    }

    static func declarations(_ libraries: LoomLibraries) -> [[String: Any]] {
        libraries.libraries.values.map { library in
            let functions: [[String: Any]] = library.functions.map { f in
                ["name": f.name, "kind": f.kind.name, "parameters": f.parameters, "optional": f.optional,
                 "access": f.access.name, "returnType": f.returnType as Any, "refusal": libraries.refusal(f.name, f) as Any]
            }
            return ["name": library.name, "binding": library.binding as Any, "functions": functions]
        }
    }

    static func compileDocument(_ source: String, prelude: String?, libraries: LoomLibraries?, trust: LoomTrust, resources: ((String) -> String?)?, modules: LoomModuleResolver? = nil, sourceID: String? = nil, theme: LoomThemeVocabulary? = nil, performanceChecks: Bool = false, warnings: ((CompileError) -> Void)?, includesSourceMap: Bool, prune: Bool = false) throws -> (document: Document, sourceMap: [Int32: Range<Int>]) {
        guard trust == .app || source.utf8.count <= LoomRuntimeLimits.sourceBytes else { throw CompileError(message: "source is larger than 1 MiB", line: 1, column: 1) }
        let registry = libraries ?? LoomLibraries.standard
        var input: [String: Any] = ["operation": "compile", "prune": prune, "source": source, "id": sourceID as Any, "prelude": prelude != nil,
                                    "trust": trust.name, "lints": warnings != nil, "checks": performanceChecks, "resources": resources != nil,
                                    "modules": modules != nil || !LoomBuiltinModules.hostNames.isEmpty]
        if let theme { input["colors"] = Array(theme.colors); input["fonts"] = Array(theme.fonts) }
        var request = try JSONSerialization.data(withJSONObject: input)
        request.append(10)
        try request.append(CompilerReply.packed(registry))
        request.append(10)
        if let prelude { request.append(contentsOf: prelude.utf8) }
        let result = try CompilerReply.request(request, modules: modules, resources: resources, warnings: warnings)
        guard let data = result.document else { throw LoomBridgeError.failed }
        var document = try Document(data: data, limits: trust == .app ? .bundled : DecodeLimits())
        if let problem = registry.violation(document, trust: trust) { throw CompileError(message: problem, line: 1, column: 1) }
        if trust < .app, document.sources.count > LoomRuntimeLimits.sourceSubscriptions { throw CompileError(message: "too many source subscriptions", line: 1, column: 1) }
        document.symbols = try result.symbols?.decoded()
        return (document, includesSourceMap ? result.map ?? [:] : [:])
    }
}

extension LoomCompiler.PreparedPrelude {
    public init(_ source: String) throws {
        text = source
        _ = try CompilerReply.request(["operation": "prepare", "source": source])
    }

    public func appending(_ source: String) throws -> Self {
        try Self(text: CompilerReply.text(["operation": "prepare", "source": text, "append": source]))
    }

    public func families(referencing texts: [String]) -> [(name: String, text: String)] {
        let reply = try? CompilerReply.request(["operation": "families", "source": text, "texts": texts])
        return reply?.sections?.compactMap { $0.count == 2 ? ($0[0], $0[1]) : nil } ?? []
    }
}

public struct LoomElementSource {
    public static func edit(_ source: String, _ operation: [String: String]) throws -> String {
        try CompilerReply.text(["operation": "edit", "source": source, "edit": operation])
    }
}

public enum LoomComponentLayout {
    public static func replacement(_ source: String, for definition: String) throws -> String {
        try CompilerReply.text(["operation": "layout", "source": source, "definition": definition])
    }
}
