import Foundation
import LoomCore

public enum LoomDocs {
    public static let referencePages = ["state", "language", "layout", "lists", "overlays", "input", "accessibility", "controls", "views", "text", "theme", "surface", "animation", "stdlib"]

    public struct HostVocabulary {
        public var colors: [String]
        public var fonts: [String]
        public var images: [String]
        public var capabilities: [String]

        public init(colors: [String] = [], fonts: [String] = [], images: [String] = [], capabilities: [String] = []) {
            self.colors = colors
            self.fonts = fonts
            self.images = images
            self.capabilities = capabilities
        }
    }

    private static let lock = NSLock()
    private static var storedPrior: ((String, String) -> Double)?
    private static var storedRoot: URL?
    private static var latest: LoomDocIndex?

    public static var functionPrior: ((_ library: String, _ qualifiedName: String) -> Double)? {
        get { lock.withLock { storedPrior } }
        set { lock.withLock { storedPrior = newValue } }
    }

    public static var repositoryRoot: URL? {
        get { lock.withLock { storedRoot } }
        set { lock.withLock { storedRoot = newValue } }
    }

    private static let engine = guide(.engine, libraries: LoomLibraries())
    private static let ownTopics = engine.topics

    public static var pages: [String] { ownTopics.dropLast(3) }
    public static var hostTopics: [String] { LoomHostProfile.current.docTopics.filter { !ownTopics.contains($0) } }
    public static var topics: [String] { topics(of: .current) }

    package static func topics(of profile: LoomHostProfile) -> [String] { ownTopics + profile.docTopics.filter { !ownTopics.contains($0) } }

    private static func guide(_ profile: LoomHostProfile, root: URL? = nil, prelude: String? = nil, components: String? = nil,
                              host: HostVocabulary = HostVocabulary(), libraries: LoomLibraries) -> LoomDocIndex {
        func list(_ items: [String]) -> Value { .list(items.map(Value.string)) }
        let pages = profile.docTopics.compactMap { topic in profile.doc(topic).map { list([topic, $0]) } }
        let documents = LoomRustPacket(.record(["host": .list([
            .bool(profile.isLoaded), profile.preludeDocs.map(Value.string) ?? .null, .list(pages), records(libraries),
            root.map { .string($0.path) } ?? .null, list(profile.tooling.docSearchPaths),
            .string(prelude ?? ""), .string(components ?? ""), .list([host.colors, host.fonts, host.images, host.capabilities].map(list))
        ])])).bytes
        return lock.withLock {
            if let latest, latest.documents == documents { return latest }
            let guide = LoomDocIndex(documents, after: latest)
            latest = guide
            return guide
        }
    }

    public static var searchIndex: LoomDocIndex {
        let profile = LoomHostProfile.current
        return guide(profile, root: repositoryRoot, prelude: profile.prelude, libraries: profile.libraries())
    }

    public static func lookup(_ query: String, limit: Int = 4000) -> String? { searchIndex.text(query, limit: limit) }

    public static func noMatches(_ text: String) -> String { missed(text, topics) }

    private static func missed(_ text: String, _ topics: [String]) -> String {
        let answer = DocAnswer(text, matching: topics, hits: 0).line
        return answer.isEmpty ? searchIndex.missed(text, topics: topics) : answer
    }

    package static func answer(_ query: String, profile: LoomHostProfile = .current, root: URL? = repositoryRoot, prelude: String?, components: String?,
                               host: HostVocabulary, libraries: LoomLibraries) -> String? {
        guide(profile, root: root, prelude: prelude, components: components, host: host, libraries: libraries).text(query, part: 1)
    }

    public static func text(_ topic: String, prelude: String? = LoomHostProfile.current.prelude, components: String? = nil, host: HostVocabulary = HostVocabulary(), libraries: @autoclosure () -> LoomLibraries = LoomHostProfile.current.libraries()) -> String? {
        guard topics.contains(topic) else { return nil }
        return guide(.current, prelude: prelude, components: components, host: host, libraries: libraries()).text(topic)
    }

    public static func page(_ topic: String) -> String? { pages.contains(topic) ? engine.text(topic) : nil }

    public static var languageReference: String { referencePages.compactMap(page).joined(separator: "\n\n") }

    public static func librariesReference(_ libraries: LoomLibraries) -> String { text("libraries", libraries: libraries) ?? "" }

    public static func reference(prelude: String?, components: String?, host: HostVocabulary) -> String {
        text("reference", prelude: prelude, components: components, host: host) ?? ""
    }

    public static func catalogSections() -> [LoomDocSection] { LoomDocIndex("catalog", true).sections }

    public static func pageSections(_ topics: [String] = pages) -> [LoomDocSection] {
        LoomDocIndex("pages", .list(topics.map(Value.string))).sections
    }

    public static func librarySections(_ libraries: LoomLibraries) -> [LoomDocSection] { LoomDocIndex("libraries", records(libraries)).sections }

    public static func engineSections(libraries: LoomLibraries? = nil, skipLibraries: Set<String> = []) -> [LoomDocSection] {
        catalogSections() + pageSections() + librarySections(LoomLibraries(libraries?.libraries.values.filter { !skipLibraries.contains($0.name) } ?? []))
    }

    public static func markdownSections(_ markdown: String, id base: String, topic: String, kind: String, maxBytes: Int = 4000, prior: Double = 1) -> [LoomDocSection] {
        LoomDocIndex("markdown", .list([.string(markdown), .string(base), .string(topic), .string(kind), .int(maxBytes), .double(prior)])).sections
    }

    public static func qualifiedName(_ library: String, _ function: String) -> String {
        function.hasPrefix(library + ".") ? function : library + "." + function
    }

    private static func records(_ libraries: LoomLibraries) -> Value {
        let prior = functionPrior
        return .list(libraries.libraries.values.sorted { $0.name < $1.name }.map { library in
            let functions: [Value] = library.functions.map { f in
                .record(["name": .string(f.name), "signature": .string(f.signature), "summary": .string(f.summary),
                         "access": .string(f.access.name), "kind": .string(f.kind.name), "permission": f.permission.map(Value.string) ?? .null,
                         "sensitive": .bool(f.sensitive != nil), "prior": .double(prior?(library.name, qualifiedName(library.name, f.name)) ?? 1)])
            }
            return .record(["name": .string(library.name), "summary": .string(library.summary), "functions": .list(functions)])
        })
    }
}
