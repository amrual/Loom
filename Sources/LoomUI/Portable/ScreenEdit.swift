import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

extension LoomScreenResolver {
    package func edit(_ op: String, id: String, _ fields: [String: Any?] = [:], signs: Bool = true) throws -> [String: Any] {
        let isComponents = id == LoomOverrideHistory.componentsID
        let screen: [String: Any?] = [
            "op": op, "folder": directory?.path, "signed": requireSignatures, "now": Date().timeIntervalSince1970,
            "id": isComponents ? nil : id, "components": isComponents, "locked": !isComponents && isLocked(id),
            "base": isComponents ? nil : currentBase(id: id), "key": signs ? signer?.signingKey?.base64EncodedString() : nil,
        ]
        return try Self.answer(screen.merging(fields) { $1 })
    }

    static func answer(_ fields: [String: Any?]) throws -> [String: Any] {
        let request: [String: Any] = ["operation": "edits", "edits": [], "index": 0, "source": "", "screen": fields.compactMapValues { $0 }]
        let input = try [UInt8](JSONSerialization.data(withJSONObject: request))
        let result = try loom_cli_request(0, input, input.count).bytes()
        let text = Data(result.dropFirst())
        guard result.first == 0 else { throw LoomOverrideError(String(decoding: text, as: UTF8.self)) }
        return try JSONSerialization.jsonObject(with: text) as? [String: Any] ?? [:]
    }
}
