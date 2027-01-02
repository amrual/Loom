import Foundation

public enum TextEditorMenuPolicy {
    public static let maxSpellingGuesses = 8
}

struct TextEditorSpellingChoice: Equatable {
    let range: NSRange
    let word: String
    let replacement: String?

    func applies(to text: NSString) -> Bool {
        range.location >= 0 && NSMaxRange(range) <= text.length && text.substring(with: range) == word
    }
}

public struct LoomMisspelling {
    public let range: NSRange
    public let word: String
    public let guesses: [String]
}
