import CLoomBridge
import LoomBridge
import Foundation

public enum LoomText {
    public static func fill(_ format: String, _ values: [String]) -> String? {
        var input = Array(format.utf8)
        for value in values { input.append(0xff); input.append(contentsOf: value.utf8) }
        return try? String(decoding: loom_page_fill(UInt64(values.count), input, input.count).bytes(), as: UTF8.self)
    }

    package static func identical(_ a: String, _ b: String) -> Bool {
        guard a.utf8.count == b.utf8.count else { return false }
        if #available(macOS 26, *) { return identical(a.utf8.span, b.utf8.span) }
        return a.utf8.elementsEqual(b.utf8)
    }

    @available(macOS 26, *)
    static func identical(_ x: Span<UInt8>, _ y: Span<UInt8>) -> Bool {
        if x.isIdentical(to: y) { return true }
        guard x.count == y.count else { return false }
        for i in x.indices where x[i] != y[i] { return false }
        return true
    }
}

#if canImport(ObjectiveC)
private let linkDetector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)

private func systemLinks(in text: String) -> [UInt32] {
    linkDetector?.matches(in: text, range: NSRange(location: 0, length: text.utf16.count)).flatMap { match -> [UInt32] in
        if let scheme = match.url?.scheme?.lowercased(), !["http", "https", "ftp", "tg", "mailto"].contains(scheme) { return [] }
        return [UInt32(match.range.location), UInt32(match.range.upperBound)]
    } ?? []
}
#endif

public func detectedTextLinks(in text: String, mentions: Bool = false, hashtags: Bool = false, commands: Bool = false, dotInMention: Bool = false) -> [(text: String, range: NSRange)] {
    let bytes = Array(text.utf8)
    let kinds: UInt32 = (mentions ? 1 : 0) | (hashtags ? 2 : 0) | (commands ? 4 : 0) | (dotInMention ? 8 : 0)
    var ends: [UInt32] = []
    func find(_ system: [UInt32]? = nil) -> Int {
        loom_text_link_batch(bytes, bytes.count, kinds, system, system?.count ?? 0, &ends, ends.count)
    }
    let room = find()
    guard room > 0 else { return [] }
    ends = [UInt32](repeating: 0, count: room)
    #if canImport(ObjectiveC)
    let count = find(systemLinks(in: text))
    #else
    let count = find()
    #endif
    let view = text.utf16
    var place = (offset: 0, index: view.startIndex)
    return stride(from: 0, to: count, by: 2).map { link in
        let range = NSRange(Int(ends[link]) ..< Int(ends[link + 1]))
        let start = view.index(place.index, offsetBy: range.location - place.offset)
        place = (range.upperBound, view.index(start, offsetBy: range.length))
        return (String(text[start ..< place.index]), range)
    }
}

public func textLinkRuns(in text: String) -> [(text: String, linked: Bool)] {
    let source = text as NSString
    var runs: [(String, Bool)] = []
    var start = 0
    for link in detectedTextLinks(in: text).sorted(by: { $0.range.location < $1.range.location }) where link.range.length > 0 {
        if start < link.range.location {
            runs.append((source.substring(with: NSRange(location: start, length: link.range.location - start)), false))
        }
        runs.append((link.text, true))
        start = NSMaxRange(link.range)
    }
    if start < source.length {
        runs.append((source.substring(from: start), false))
    }
    return runs
}
