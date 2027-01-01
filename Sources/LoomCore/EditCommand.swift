public struct LoomAppText {
    public let key: String
    public let fallback: String

    public init(_ key: String, _ fallback: String) { (self.key, self.fallback) = (key, fallback) }

    public func text(_ localized: (String) -> String?) -> String {
        guard let text = localized(key), text != key else { return fallback }
        return text
    }
}

public enum LoomEditCommand: Hashable {
    case undo, redo, cut, copy, paste, delete, selectAll, copyLink
    case guess(String), noGuesses, ignoreSpelling, learnSpelling

    public static let editing: [LoomEditCommand] = [.undo, .redo, .cut, .copy, .paste, .delete, .selectAll]
}
