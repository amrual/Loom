import Foundation
import LoomCore
import LoomBridge

public enum LoomComponentContracts {
    public static func probe(_ contract: LoomComponentContract) throws -> (String, [StateSlot]) {
        let reply = try CompilerReply.request(["operation": "probe", "name": contract.name, "source": contract.sample])
        guard let source = reply.text, let names = reply.bindings else {
            throw CompileError(message: "Invalid component probe", line: 1, column: 1)
        }
        return (source, names.map { StateSlot(name: $0, initial: .string("")) })
    }

    public static func check(_ contract: LoomComponentContract, prelude: LoomCompiler.PreparedPrelude, spent: (Int) -> Void = { _ in }) throws {
        struct Check: Encodable {
            let operation = "checkContract"
            let source: String
            let contract: LoomComponentContract
        }
        let data = try JSONEncoder().encode(Check(source: prelude.text, contract: contract))
        _ = try CompilerReply.request(data, spent: spent)
    }
}

public enum LoomSkinComposer {
    private struct Request: Encodable {
        let operation = "compose"
        let source, protectedBase: String
        let contracts: [String: LoomComponentContract]
        let layers: [LoomSkinLayer]
        let checking: Bool
    }

    private struct Question: Decodable {
        let name: String
        let legacy: String?
        let bytes, steps: Int?
    }

    public static func compose(prelude base: String, protectedPrelude protectedBase: String, contracts: [String: LoomComponentContract],
                               definition: (String) -> String?, layers: [LoomSkinLayer], checksOfficialLayers: Bool = true,
                               refusing: (_ bytes: Int, _ steps: Int, _ name: String) -> String? = { _, _, _ in nil }, legacy: (String, String) throws -> String) -> LoomSkinComposition {
        let request = Request(source: base, protectedBase: protectedBase, contracts: contracts, layers: layers, checking: checksOfficialLayers)
        func answer(_ bytes: [UInt8]) -> [UInt8]? {
            guard let query = try? JSONDecoder().decode(Question.self, from: Data(bytes)) else { return nil }
            do {
                if let source = query.legacy { return try Array(JSONEncoder().encode(legacy(query.name, source))) }
                let result: String?
                if let size = query.bytes, let steps = query.steps {
                    result = refusing(size, steps, query.name)
                } else {
                    result = definition(query.name)
                }
                return try Array(JSONEncoder().encode(result))
            } catch { return try? Array(JSONEncoder().encode(["error": String(describing: error)])) }
        }
        do {
            let response = try withoutActuallyEscaping(answer) { resolve in
                try CompilerReply.request(JSONEncoder().encode(request), fixture: resolve)
            }
            guard let result = response.composition else { throw LoomBridgeError.failed }
            return result
        } catch {
            return LoomSkinComposition(prelude: base, failures: [:], implementations: [:], refusal: String(describing: error))
        }
    }
}
