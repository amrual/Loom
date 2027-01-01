import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

package enum LoomToolRequest {
    package static func run(_ operation: String, _ fields: [String: Any]) throws -> Data {
        var request = fields
        request["operation"] = operation
        let input = try [UInt8](JSONSerialization.data(withJSONObject: request))
        return try send(["step", "contracts", "profile", "live", "mockup", "toolSpecs", "readBytes"].contains(operation) ? 1 : 0, input)
    }

    package final class DemoTransfer {
        private let handle: LoomBridgeObject

        package init(folder: URL, revision: String?, reuse: Bool) throws {
            let data = try Array(JSONSerialization.data(withJSONObject: ["folder": folder.path, "revision": revision ?? "", "reuse": reuse]))
            handle = try LoomBridgeObject(loom_cli_request(5, data, data.count))
        }

        package func submit(_ path: String = "", _ data: Data? = nil) throws -> Data {
            var input = (0 ..< 8).map { UInt8(truncatingIfNeeded: handle.id >> ($0 * 8)) }
            input.reserveCapacity(input.count + path.utf8.count + 1 + (data?.count ?? 0))
            input.append(contentsOf: path.utf8)
            input.append(0)
            if let data { input.append(contentsOf: data) }
            return Data(try loom_cli_request(6, input, input.count).bytes())
        }
    }

    static func send(_ kind: UInt64, _ input: [UInt8]) throws -> Data {
        let result = try loom_cli_request(kind, input, input.count).bytes()
        guard let status = result.first else { throw LoomBridgeError.failed }
        guard status == 0 else { throw LoomToolError(String(decoding: result.dropFirst(), as: UTF8.self)) }
        return Data(result.dropFirst())
    }

    static func environment(_ registry: LoomLibraries, prelude: String?) throws -> [String: Any] {
        var request: [String: Any] = [:]
        request["prelude"] = prelude
        request["modules"] = Dictionary(uniqueKeysWithValues: LoomHostModules.names.map { ($0, LoomHostModules.text($0) ?? "") })
        if registry.libraries != LoomLibraries.standard.libraries {
            request["libraries"] = try registry.libraries.values.map { try JSONSerialization.jsonObject(with: LoomLibraryManifest.data($0)) }
        }
        return request
    }

    static func usage(_ command: String, _ flags: [String], developer: Bool) -> String {
        do {
            return String(decoding: try run("usage", ["command": command, "flags": flags, "developer": developer]), as: UTF8.self)
        } catch {
            return String(describing: error)
        }
    }
}
