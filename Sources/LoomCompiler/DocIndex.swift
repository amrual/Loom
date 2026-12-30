import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

struct DocAnswer {
    var text: String?, next = 0, line = ""
    var words: [String] = [], terms: [LoomDocText.QueryTerm] = []
    var hits: [(position: Int, score: Double, parts: [Double], matched: [String])] = []
    var topics: [String] = [], sections: [LoomDocSection] = []

    init(_ query: String?, in text: String? = nil, matching words: [String]? = nil, part: Int = 0, limit: Int? = nil, hits count: Int? = nil,
         links: [String] = [], of documents: LoomBridgeObject? = nil) {
        let question = LoomRustPacket(.list([query.map(Value.string) ?? .null, text.map(Value.string) ?? .null, words.map { .list($0.map(Value.string)) } ?? .null,
                                             .int(part), limit.map(Value.int) ?? .null, count.map(Value.int) ?? .null, .list(links.map(Value.string))])).bytes
        let bytes = try? withExtendedLifetime(documents) { try loom_doc_query(documents?.id ?? 0, question, question.count).bytes() }
        var reader = LoomRustReader(bytes ?? [])
        for (text, next) in reader.items({ input in input.text().flatMap { text in input.count().map { (text, $0) } } }) ?? [] {
            (self.text, self.next) = (text, next)
        }
        line = reader.text() ?? ""
        self.words = reader.items { $0.text() } ?? []
        terms = reader.items { input in
            guard let text = input.text(), let weight = input.double(), let phrase = input.byte() else { return nil }
            return LoomDocText.QueryTerm(text: text, weight: weight, phrase: phrase != 0)
        } ?? []
        hits = reader.items { input in
            guard let position = input.count(), let score = input.double(), let parts = input.items({ $0.double() }),
                  let matched = input.items({ $0.text() }) else { return nil }
            return (position, score, parts, matched)
        } ?? []
        topics = reader.items { $0.text() } ?? []
        sections = reader.items { input in
            guard let id = input.text(), let title = input.text(), let kind = input.text(), let names = input.text(),
                  let keywords = input.text(), let text = input.text(), let prior = input.double() else { return nil }
            return LoomDocSection(id: id, title: title, kind: kind, names: names, keywords: keywords, text: text, prior: prior)
        } ?? []
    }
}

public enum LoomDocText {
    public struct QueryTerm: Equatable {
        public let text: String, weight: Double, phrase: Bool
    }

    public static func words(_ text: String) -> [String] { DocAnswer(text).words }
    public static func queryTerms(_ query: String) -> [QueryTerm] { DocAnswer(query).terms }
    public static func excerpt(_ text: String, matching terms: Set<String>) -> String { DocAnswer(nil, in: text, matching: Array(terms)).line }
}

public final class LoomDocIndex {
    public struct Hit {
        public let section: LoomDocSection, score: Double, parts: [Double]
        public let matched: Set<String>
    }

    let documents: [UInt8]
    private let kept: LoomBridgeObject?
    private let lock = NSLock()
    private var listed: [LoomDocSection]?

    init(_ documents: [UInt8], after previous: LoomDocIndex? = nil) {
        self.documents = documents
        kept = try? withExtendedLifetime(previous) { try LoomBridgeObject(loom_doc_index(previous?.kept?.id ?? 0, documents, documents.count)) }
    }

    convenience init(_ source: String, _ value: Value) { self.init(LoomRustPacket(.record([source: value])).bytes) }

    public convenience init(_ sections: [LoomDocSection]) {
        var seen: Set<String> = []
        let own = sections.filter { seen.insert($0.id).inserted }
        self.init("sections", .list(own.map { section in
            .list([section.id, section.title, section.kind, section.names, section.keywords, section.text].map(Value.string) + [.double(section.prior)])
        }))
        listed = own
    }

    public var sections: [LoomDocSection] {
        lock.lock()
        defer { lock.unlock() }
        if let listed { return listed }
        let sections = DocAnswer(nil, of: kept).sections
        listed = sections
        return sections
    }

    var topics: [String] { DocAnswer("", of: kept).topics }

    func text(_ query: String, part: Int = 0, limit: Int? = nil) -> String? { DocAnswer(query, part: part, limit: limit, of: kept).text }

    func missed(_ query: String, topics: [String]) -> String { DocAnswer(query, matching: topics, hits: 0, of: kept).line }

    public func section(_ id: String) -> LoomDocSection? {
        sections.first { $0.id == id } ?? sections.first { $0.id.caseInsensitiveCompare(id) == .orderedSame }
    }

    public func search(_ query: String, kinds: Set<String>? = nil, budget: Int = 6000, maxHits: Int = 8, read: (String) -> String) -> String? {
        found(query, kinds.map(Array.init), budget, maxHits, read)
    }

    private func found(_ query: String, _ kinds: [String]?, _ budget: Int, _ count: Int, _ read: (String) -> String) -> String? {
        var links: [String] = []
        while true {
            let answer = DocAnswer(query, matching: kinds, limit: budget, hits: count, links: links, of: kept)
            guard answer.next != 0 else { return answer.text }
            links.append(read(answer.line))
        }
    }

    public static func clip(_ text: String, _ limit: Int) -> String { DocAnswer(nil, in: text, limit: limit).text ?? "" }

    public func rank(_ query: String, kinds: Set<String>? = nil, limit: Int = 10) -> [Hit] {
        DocAnswer(query, matching: kinds.map(Array.init), hits: limit, of: kept).hits.compactMap { hit in
            guard sections.indices.contains(hit.position) else { return nil }
            return Hit(section: sections[hit.position], score: hit.score, parts: hit.parts, matched: Set(hit.matched))
        }
    }

    public func read(_ id: String, part: Int = 1, limit: Int = 8000, read: (String, Int) -> String) -> String? {
        let answer = DocAnswer(id, part: max(1, part), limit: limit, of: kept)
        return answer.text.map { answer.next == 0 ? $0 : $0 + read(id, answer.next) }
    }

    public static func contents(_ markdown: String, title: String, part: Int, limit: Int, read: (Int) -> String) -> String {
        let answer = DocAnswer(title, in: markdown, part: part, limit: limit)
        return (answer.text ?? "") + (answer.next == 0 ? "" : read(answer.next))
    }
}
