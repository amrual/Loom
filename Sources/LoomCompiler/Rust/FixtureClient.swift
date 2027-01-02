import Foundation
import LoomBridge
import LoomCore

extension LoomCompiler {
    package static func expectationFailure(_ source: String, functions: Set<String>, resolve: (String, [Value]) throws -> Value) throws -> String? {
        func request(_ operation: String) throws -> CompilerReply {
            let request: [String: Any] = ["operation": operation, "source": source, "functions": Array(functions)]
            var failure: Error?
            let reply = try withoutActuallyEscaping(resolve) { call in
                try CompilerReply.request(request, fixture: { bytes in
                    guard case let .list(args)? = LoomJSON.decodeUTF8(Data(bytes), maxBytes: 1 << 24, maxNodes: 1 << 20, maxDepth: 48, strict: true),
                          case let .string(name)? = args.first else { return nil }
                    do { return try LoomJSON.fixtureReply(call(name, Array(args.dropFirst()))) }
                    catch { failure = error; return nil }
                })
            }
            if let failure { throw failure }
            return reply
        }

        let reply = try request("evaluate")
        if let message = reply.fixtureError { return message }
        guard let text = reply.text,
              let value = LoomJSON.decodeUTF8(Data(text.utf8), maxBytes: 1 << 24, maxNodes: 1 << 20, maxDepth: 48, strict: true) else {
            throw LoomBridgeError.failed
        }
        if value.isTruthy { return nil }
        if let reason = try? request("failure").text { return "expectation failed: \(reason)" }
        let expression = try CompilerReply.text(["operation": "expression", "source": source])
        return "expectation failed: \(expression) is \(value.text)"
    }
}
