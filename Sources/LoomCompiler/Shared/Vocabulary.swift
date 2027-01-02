import LoomCore

public enum LoomSyntax {
    public static let views: [String] = {
        var reader = LoomRustReader(LoomCompilerCall.answer(#"{"operation":"syntaxViews"}"#))
        return reader.items(minimum: 4) { $0.text() } ?? []
    }()
}
