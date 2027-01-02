import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

public struct LoomLibraryManifest: Codable {
    struct Function: Codable {
        struct Parameter: Codable {
            let name: String
            let type: String
            let nullable: Bool
        }

        let name: String
        let parameters: [String]
        let parameterDetails: [Parameter]?
        let optional: Int
        let kind: String
        let access: String
        let summary: String
        let permission: String?
        let returnType: String?
        let examples: [String]?
        let sensitive: String?
    }

    let name: String
    let summary: String
    let binding: String?
    let functions: [Function]

    public static func load(_ file: URL) throws -> LoomLibrary {
        guard let only = try read("library", file).0.first else { throw LoomBridgeError.failed }
        return only
    }

    static func read(_ operation: String, _ url: URL) throws -> ([LoomLibrary], Data) {
        let request = ["operation": operation, "path": url.standardizedFile.path]
        let input = try Array(JSONSerialization.data(withJSONObject: request))
        let bytes = try loom_cli_request(1, input, input.count).bytes()
        var reply = LoomRustReader(bytes)
        guard reply.byte() == 0 else { throw LoomToolError(String(decoding: bytes.dropFirst(), as: UTF8.self)) }
        guard let libraries = reply.items(minimum: 16, LoomLibrary.init) else { throw LoomBridgeError.failed }
        if reply.isAtEnd { return (libraries, Data()) }
        guard let count = reply.count(), reply.slice(count) != nil, reply.isAtEnd else { throw LoomBridgeError.failed }
        return (libraries, Data(bytes.suffix(count)))
    }

    public static func data(_ library: LoomLibrary) throws -> Data {
        let functions = library.functions.map { function -> Function in
            let details = function.parameterTypes.count == function.parameters.count && !function.parameters.isEmpty
                ? zip(function.parameters, function.parameterTypes).map { name, type in
                    Function.Parameter(name: name, type: type.hasSuffix("?") ? String(type.dropLast()) : type, nullable: type.hasSuffix("?"))
                }
                : nil
            return Function(name: function.name, parameters: function.parameters, parameterDetails: details, optional: function.optional,
                            kind: function.kind.name, access: function.access.name, summary: function.summary, permission: function.permission,
                            returnType: function.returnType, examples: function.example.map { [$0] }, sensitive: function.sensitive.map { String(describing: $0) })
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        return try encoder.encode(LoomLibraryManifest(name: library.name, summary: library.summary, binding: library.binding, functions: functions))
    }
}
