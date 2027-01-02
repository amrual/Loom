import Foundation
import LoomBridge
import LoomCore

final class LoomEditor {
    private let lock = NSLock()
    private var made: (object: LoomBridgeObject, host: String, docs: String?)?

    var object: LoomBridgeObject? { made?.object }

    fileprivate func prepared(_ data: LoomCompletionData) -> LoomBridgeObject? {
        let host = LoomHostProfile.current, docs = host.preludeDocs
        lock.lock()
        defer { lock.unlock() }
        if let made, made.host == host.name, made.docs == docs { return made.object }
        let options: [String: Any] = ["name": host.name, "prelude": data.prelude as Any, "docs": docs as Any,
            "colors": data.colorTokens, "fonts": data.fontStyles, "images": data.images, "keys": data.localizationKeys,
            "libraries": data.libraries.map(\.manifest), "trust": data.trust.rawValue, "grants": data.grantedPermissions.map(Array.init) as Any,
            "points": data.pluginExtensionPoints.map(\.fields), "libraryOrder": data.hints.libraryOrder,
            "stringChoices": data.hints.stringChoices.mapValues { ["detail": $0.detail, "values": $0.values] as [String: Any] },
            "shapes": data.hints.recordShapes.map { ["equals": $0.equals, "contains": $0.contains, "shape": $0.shape] as [String: Any] }]
        guard let bytes = try? Array(JSONSerialization.data(withJSONObject: options)),
              let object = try? LoomBridgeObject(CompilerReply.run(Array(#"{"operation":"completionIndex"}"#.utf8), fixture: { _ in bytes })) else { return nil }
        made = (object, host.name, docs)
        return object
    }
}

extension LoomCompletionData {
    func ask(_ source: String, place: Int? = nil, call: Int? = nil, pointer: Int? = nil, search: (query: String, filter: LoomBrowserFilter)? = nil) -> LoomRustReader? {
        let search = search.map { Value.list([.string($0.query), .string($0.filter.rawValue)]) }
        guard let object = editor.prepared(self) else { return nil }
        let question = LoomRustPacket(.list([.int(Int(bitPattern: UInt(object.id))), .string(source), sourceID.map(Value.string) ?? .null,
                                             .bool(moduleResolver != nil), place.map(Value.int) ?? .null, call.map(Value.int) ?? .null,
                                             pointer.map(Value.int) ?? .null, search ?? .null, .list([])]))
        let bytes = try? withExtendedLifetime(object) { try CompilerReply.run([0] + question.bytes, modules: moduleResolver).bytes() }
        guard var input = bytes.map({ LoomRustReader($0) }), input.count() == 0 else { return nil }
        return input
    }
}

extension LoomLibrary {
    fileprivate var manifest: [String: Any] {
        let items: [[String: Any]] = functions.map { f in
            let details = zip(f.parameters, f.parameterTypes).map { ["name": $0, "type": $1] }
            return ["name": f.name, "parameters": f.parameters, "parameterDetails": details, "optional": f.optional,
                    "kind": f.kind.name, "access": f.access.name, "returnType": f.returnType as Any,
                    "summary": f.summary, "permission": f.permission as Any, "examples": [f.example].compactMap { $0 }]
        }
        return ["name": name, "functions": items, "summary": summary]
    }
}

extension LoomDocEntry {
    fileprivate var fields: [String: Any] {
        let parameters: [[String: Any]] = parameters.map {
            ["name": $0.name, "type": $0.type as Any, "default": $0.defaultValue as Any, "optional": $0.optional, "summary": $0.summary as Any]
        }
        return ["name": name, "qualifiedName": qualifiedName, "category": category, "signature": signature, "parameters": parameters,
                "returnType": returnType as Any, "returnShape": returnShape as Any, "access": access?.rawValue as Any, "permission": permission as Any,
                "summary": summary, "detail": detail, "example": example as Any, "insert": insertTemplate as Any]
    }
}

extension LoomRustReader {
    mutating func optionalText() -> String? { byte() == 1 ? text() : nil }

    mutating func symbolRange() -> NSRange? {
        guard let location = count(), let length = count() else { return nil }
        return NSRange(location: location, length: length)
    }

    mutating func completionItem() -> LoomCompletionItem? {
        guard let label = text(), let insert = text(), let detail = text(), let kind = text().flatMap(LoomCompletionItem.Kind.init(rawValue:)),
              let again = byte(), let changed = byte() else { return nil }
        var edit: LoomCompletionItem.Edit?
        if changed != 0 {
            guard let range = symbolRange(), let text = text() else { return nil }
            edit = .init(range: range, text: text)
        }
        guard let doc = docEntry() else { return nil }
        var item = LoomCompletionItem(label: label, insert: insert, detail: detail, kind: kind, signature: kind == .string ? "\"\(label)\"" : doc.signature,
                                      summary: doc.summary, access: doc.access, permission: doc.permission, doc: doc, retriggerCompletion: again != 0)
        item.edit = edit
        return item
    }

    private mutating func parameterDoc() -> LoomParameterDoc? {
        guard let name = text() else { return nil }
        let type = optionalText(), fallback = optionalText()
        guard let optional = byte() else { return nil }
        return LoomParameterDoc(name: name, type: type, defaultValue: fallback, optional: optional != 0, summary: optionalText())
    }

    mutating func docEntry() -> LoomDocEntry? {
        guard let name = text(), let title = text(), let kind = text().flatMap(LoomDocEntry.Kind.init(rawValue:)), let signature = text(),
              let category = text(), let parameters = items(minimum: 8, { $0.parameterDoc() }) else { return nil }
        let returns = optionalText(), shape = optionalText(), access = byte().flatMap(LoomAccess.init(rawValue:)), permission = optionalText()
        guard let summary = text(), let detail = text() else { return nil }
        let example = optionalText(), insert = optionalText()
        guard let origin = byte() else { return nil }
        let place: LoomDocSource?
        switch origin {
        case 1: place = symbolRange().map(LoomDocSource.document)
        case 2: place = text().map { LoomDocSource.library(name: $0, function: optionalText()) }
        case 3: place = text().map { LoomDocSource.module(path: $0, symbol: name) }
        case 4: place = symbolRange().flatMap { range in text().map { LoomDocSource.prelude(symbol: name, range: range, snippet: $0) } }
        case 5: place = text().flatMap { topic in text().map { LoomDocSource.languageDoc(topic: topic, section: $0) } }
        default: place = nil
        }
        return LoomDocEntry(name: name, qualifiedName: title, category: category, kind: kind, signature: signature, parameters: parameters,
                            returnType: returns, returnShape: shape, access: access, permission: permission, summary: summary, detail: detail,
                            example: example, insertTemplate: insert, sourceLocation: place)
    }
}
