import CLoomBridge
import Foundation
import LoomBridge

extension VM {
    static let hostKey = "LoomCore.VM.environment"

    static func eval(_ bytes: [UInt8], index: Int, slots: [Value], locals: [Value], functions: [Value] = [], env: LoomEnvironment?, work: inout Int) -> Value {
        guard let expression = UInt32(exactly: index), locals.count <= 255, slots.count <= 4096 else { return .null }
        let payload = LoomRustPacket(.list([.list(slots), .list(locals)] + functions)).bytes
        let thread = Thread.current.threadDictionary, previous = thread[hostKey]
        thread[hostKey] = env
        defer { thread[hostKey] = previous }
        guard let answer = try? loom_expression_evaluate(bytes, bytes.count, expression, false, payload, payload.count, LoomRustSession.ask).bytes() else { return .null }
        var reader = LoomRustReader(answer)
        guard let spent = reader.count(), let result = reader.value(), reader.isAtEnd else { return .null }
        work += spent
        return result
    }

    public static func fill(_ format: String, _ values: [String]) -> String? { LoomText.fill(format, values) }

    static func library(_ name: String, _ args: [Value]) -> Value {
        var work = 0
        return eval([], index: 0, slots: [], locals: args, functions: [.string(name)], env: nil, work: &work)
    }
}
