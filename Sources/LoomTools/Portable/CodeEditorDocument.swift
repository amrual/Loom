import LoomCompiler
import LoomCore
import LoomUI

private func orNull(_ text: String?) -> Value { text.map(Value.string) ?? .null }

extension LoomParameterDoc {
    var record: Value { ["name": .string(name), "type": orNull(type), "default": orNull(defaultValue), "optional": .bool(self.optional), "summary": orNull(summary)] }
}

extension LoomDocEntry {
    var record: Value {
        ["name": .string(qualifiedName), "kind": .string(kind.rawValue), "signature": .string(signature), "category": .string(category), "parameters": .list(parameters.map(\.record)),
         "returns": orNull(returnType), "shape": orNull(returnShape), "access": orNull(access?.name), "permission": orNull(permission),
         "summary": .string(summary), "detail": .string(detail), "example": orNull(example), "snippet": snippet]
    }

    private var snippet: Value { if case let .prelude(_, _, text)? = sourceLocation { .string(text) } else { .null } }
}

extension LoomCompletionItem {
    var record: Value {
        ["label": .string(label), "insert": .string(insert), "detail": .string(detail), "kind": .string(kind.rawValue), "summary": .string(summary), "access": orNull(access?.name),
         "permission": orNull(permission), "doc": doc?.record ?? .null]
    }
}

extension LoomSignatureHelp {
    var record: Value {
        ["name": .string(name), "signature": .string(signature), "parameters": .list(parameters.map(\.record)), "active": .int(activeParameter),
         "summary": .string(summary), "returns": orNull(doc?.returnType)]
    }

    var width: Double {
        let call = "\(name)(\(parameters.map(\.displayLabel).joined(separator: ", ")))\(doc?.returnType.map { $0.isEmpty ? "" : " -> \($0)" } ?? "")"
        return Double(LoomTextMetrics.width(parameters.isEmpty ? signature : call, font: FontSpec(size: 11.5, monospaced: true)))
    }
}
