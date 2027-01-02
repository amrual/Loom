#if LOOM_PORTABLE
import CLoomBridge
import Foundation
import LoomBridge

enum LoomTypingRules {
    typealias Kinds = LoomTextCheckingSession.SubstitutionKinds
    typealias Candidate = LoomTextCheckingSession.SubstitutionCandidate

    private static let fallbackMarks: [UInt16] = ["ru", "el", "hy", "he", "ar", "ka", "ko", "hi", "bn", "en"].flatMap(encodeMarks)

    private static func encodeMarks(_ tag: String) -> [UInt16] {
        let locale = Locale(identifier: tag)
        let fields = [tag,
                      locale.quotationBeginDelimiter ?? "\u{201C}",
                      locale.quotationEndDelimiter ?? "\u{201D}",
                      locale.alternateQuotationBeginDelimiter ?? "\u{2018}",
                      locale.alternateQuotationEndDelimiter ?? "\u{2019}"]
        return fields.flatMap { [UInt16(clamping: $0.utf16.count)] + $0.utf16 }
    }

    static func substitutions(_ kinds: Kinds, in text: NSString, range: NSRange, languages: [String] = Locale.preferredLanguages) -> [Candidate] {
        guard kinds.contains(.quote) || kinds.contains(.dash) else { return [] }
        let start = text.paragraphRange(for: NSRange(location: range.location, length: 0)).location
        let letters = Array(text.substring(with: NSRange(location: start, length: NSMaxRange(range) - start)).utf16)
        let preferred = languages.isEmpty ? ["en"] : languages
        let marks: [UInt16] = kinds.contains(.quote) ? preferred.flatMap(encodeMarks) + fallbackMarks : []
        let answer = loom_typing_substitutions(letters, letters.count, range.location - start, kinds.contains(.quote), kinds.contains(.dash), marks, marks.count)
        let rows = (try? answer.numbers())?.map { Int($0) } ?? []
        var found: [Candidate] = []
        var at = 0
        while at + 4 <= rows.count, at + 4 + rows[at + 3] <= rows.count {
            let end = at + 4 + rows[at + 3]
            let replacement = rows[at + 4 ..< end].map { UInt16(truncatingIfNeeded: $0) }
            found.append(Candidate(kind: rows[at] == 0 ? .quote : .dash, range: NSRange(location: rows[at + 1] + start, length: rows[at + 2]), replacement: String(decoding: replacement, as: UTF16.self)))
            at = end
        }
        return found
    }
}
#endif
