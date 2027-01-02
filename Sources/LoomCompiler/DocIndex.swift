import LoomBridge
import LoomCore

func docQuery(_ query: String?, in text: String? = nil, matching words: [String]? = nil, part: Int = 0, limit: Int? = nil, hits count: Int? = nil,
              links: [String] = [], of documents: LoomBridgeObject? = nil) -> LoomRustReader {
    let question = LoomRustPacket(.list([query.map(Value.string) ?? .null, text.map(Value.string) ?? .null, words.map { .list($0.map(Value.string)) } ?? .null,
                                         .int(part), limit.map(Value.int) ?? .null, count.map(Value.int) ?? .null, .list(links.map(Value.string))])).bytes
    let bytes = try? withExtendedLifetime(documents) { try CompilerReply.run(Array(#"{"operation":"documentQuery","documents":\#(documents?.id ?? 0)}"#.utf8), fixture: { _ in question }).bytes() }
    return LoomRustReader(bytes ?? [])
}

private extension LoomRustReader {
    mutating func docSection() -> LoomDocSection? {
        guard let id = text(), let title = text(), let kind = text(), let names = text(),
              let keywords = text(), let text = text(), let prior = double() else { return nil }
        return LoomDocSection(id: id, title: title, kind: kind, names: names, keywords: keywords, text: text, prior: prior)
    }
}

public enum LoomDocText {
    public struct QueryTerm: Equatable {
        public let text: String, phrase: Bool
    }

    public static func words(_ text: String) -> [String] {
        var input = docQuery(nil, in: text)
        return input.items { $0.text() } ?? []
    }

    public static func queryTerms(_ query: String) -> [QueryTerm] {
        var input = docQuery(query)
        return input.items { reader in
            guard let text = reader.text(), let phrase = reader.byte() else { return nil }
            return QueryTerm(text: text, phrase: phrase != 0)
        } ?? []
    }

    public static func excerpt(_ text: String, matching terms: Set<String>) -> String {
        var answer = docQuery(nil, in: text, matching: Array(terms))
        return answer.text() ?? ""
    }
}

public final class LoomDocIndex {
    public struct Hit {
        public let section: LoomDocSection, score: Double, parts: [Double]
        public let matched: Set<String>
    }

    let documents: [UInt8]
    private let kept: LoomBridgeObject?

    init(_ documents: [UInt8], after previous: LoomDocIndex? = nil) {
        self.documents = documents
        kept = try? withExtendedLifetime(previous) { try LoomBridgeObject(CompilerReply.run(Array(#"{"operation":"documentIndex","documents":\#(previous?.kept?.id ?? 0)}"#.utf8), fixture: { _ in documents })) }
    }

    convenience init(_ source: String, _ value: Value) { self.init(LoomRustPacket(.record([source: value])).bytes) }

    public convenience init(_ sections: [LoomDocSection]) {
        self.init("sections", .list(sections.map { section in
            .list([section.id, section.title, section.kind, section.names, section.keywords, section.text].map(Value.string) + [.double(section.prior)])
        }))
    }

    public var sections: [LoomDocSection] {
        var answer = docQuery(nil, of: kept)
        return answer.items { $0.docSection() } ?? []
    }

    var topics: [String] {
        var answer = docQuery("", of: kept)
        return answer.items { $0.text() } ?? []
    }

    func text(_ query: String, part: Int = 0, limit: Int? = nil) -> String? {
        guard let kept, !query.isEmpty else { return nil }
        var answer = docQuery(query, part: part, limit: limit, of: kept)
        return answer.text()
    }

    func missed(_ query: String, topics: [String]) -> String {
        var answer = docQuery(query, matching: topics, hits: 0, of: kept)
        return answer.text() ?? ""
    }

    public func section(_ id: String) -> LoomDocSection? {
        var answer = docQuery(id, part: -1, of: kept)
        return answer.docSection()
    }

    public func search(_ query: String, kinds: Set<String>? = nil, budget: Int = 6000, maxHits: Int = 8, read: (String) -> String) -> String? {
        let kinds = kinds.map(Array.init)
        var links: [String] = []
        while true {
            var answer = docQuery(query, matching: kinds, limit: budget, hits: maxHits, links: links, of: kept)
            guard let continuation = answer.byte(), let text = answer.text() else { return nil }
            if continuation == 0 { return text }
            links.append(read(text))
        }
    }

    public static func clip(_ text: String, _ limit: Int) -> String {
        var answer = docQuery(nil, in: text, limit: limit)
        return answer.text() ?? ""
    }

    public func rank(_ query: String, kinds: Set<String>? = nil, limit: Int = 10) -> [Hit] {
        guard limit > 0 else { return [] }
        var answer = docQuery(query, matching: kinds.map(Array.init), hits: limit, of: kept)
        return answer.items { input in
            guard let section = input.docSection(), let score = input.double(),
                  let parts = input.items({ $0.double() }), let matched = input.items({ $0.text() }) else { return nil }
            return Hit(section: section, score: score, parts: parts, matched: Set(matched))
        } ?? []
    }

    public func read(_ id: String, part: Int = 1, limit: Int = 8000, read: (String, Int) -> String) -> String? {
        var answer = docQuery(id, part: max(1, part), limit: limit, of: kept)
        guard let text = answer.text(), let next = answer.count() else { return nil }
        return next == 0 ? text : text + read(id, next)
    }

    public static func contents(_ markdown: String, title: String, part: Int, limit: Int, read: (Int) -> String) -> String {
        var answer = docQuery(title, in: markdown, part: part, limit: limit)
        guard let text = answer.text(), let next = answer.count() else { return "" }
        return next == 0 ? text : text + read(next)
    }
}
