import Foundation

public enum LoomShownTextSelection {
    private static func slice<V: Collection>(_ view: V, _ range: Range<Int>, in scalars: String.UnicodeScalarView) -> String? where V.Index == String.Index {
        guard range.lowerBound >= 0, range.upperBound <= view.count, let s = view.index(view.startIndex, offsetBy: range.lowerBound).samePosition(in: scalars), let e = view.index(view.startIndex, offsetBy: range.upperBound).samePosition(in: scalars) else { return nil }
        return String(scalars[s..<e])
    }

    public static func copy(in string: NSString, utf16 range: NSRange) -> String? {
        guard (0...string.length).contains(range.location), (0...string.length - range.location).contains(range.length) else { return nil }
        let text = string as String
        return slice(text.utf16, range.location..<range.location + range.length, in: text.unicodeScalars)
    }

    public static func copy(in text: String, utf8 range: Range<Int>) -> String? { slice(text.utf8, range, in: text.unicodeScalars) }
}
