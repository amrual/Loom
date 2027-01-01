import Foundation

public struct LoomPreludeBundle: Equatable {
    public struct Family: Equatable {
        public var name: String
        public var text: String

        public init(name: String, text: String) {
            self.name = name
            self.text = text
        }
    }

    public static let marker = "//@family "

    public var core: String
    public var families: [Family]

    public init(core: String, families: [Family]) {
        self.core = core
        self.families = families
    }

    public init?(_ text: String) {
        var reply = LoomRustReader(LoomCompilerCall.answer(#"{"operation":"preludeSections"}"#, Array(text.utf8)))
        guard let core = reply.text(), let families = reply.items(minimum: 8, { r -> Family? in
            guard let name = r.text(), let text = r.text() else { return nil }
            return Family(name: name, text: text)
        }), reply.isAtEnd else { return nil }
        self.init(core: core, families: families)
    }

    public var text: String {
        var out = core
        for family in families {
            out += "\n" + Self.marker + family.name + "\n" + family.text
        }
        return out
    }
}

public enum LoomPreludeNames {
    public static func declared(in text: String) -> [String] {
        var reply = LoomRustReader(LoomCompilerCall.answer(#"{"operation":"preludeNames"}"#, Array(text.utf8)))
        return reply.items(minimum: 4) { $0.text() } ?? []
    }
}
