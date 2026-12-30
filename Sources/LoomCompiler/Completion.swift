import Foundation
import LoomBridge
import LoomCore

public struct LoomCompletionData {
    private(set) var editor = LoomEditor()

    public var prelude: String? { didSet { forgetEditor() } }
    public var colorTokens: [String] { didSet { forgetEditor() } }
    public var fontStyles: [String] { didSet { forgetEditor() } }
    public var images: [String] { didSet { forgetEditor() } }
    public var localizationKeys: [String] { didSet { forgetEditor() } }
    public var moduleResolver: LoomModuleResolver? { didSet { forgetEditor() } }
    public var sourceID: String? { didSet { forgetEditor() } }
    public var libraries: [LoomLibrary] = LoomLibraries.standard.libraries.values.sorted { $0.name < $1.name } { didSet { forgetEditor() } }
    public var trust: LoomTrust = .app { didSet { forgetEditor() } }
    public var grantedPermissions: Set<String>? { didSet { forgetEditor() } }
    public var pluginExtensionPoints: [LoomDocEntry] = [] { didSet { forgetEditor() } }
    public var hints: LoomCompletionHints = LoomHostProfile.current.tooling.completion { didSet { forgetEditor() } }

    public init(prelude: String? = nil, colorTokens: [String] = [], fontStyles: [String] = [], images: [String] = [], localizationKeys: [String] = [], libraries: [LoomLibrary]? = nil, trust: LoomTrust = .app, grantedPermissions: Set<String>? = nil) {
        (self.prelude, self.colorTokens, self.fontStyles) = (prelude, colorTokens, fontStyles)
        (self.images, self.localizationKeys) = (images, localizationKeys)
        if let libraries { self.libraries = libraries }
        (self.trust, self.grantedPermissions) = (trust, grantedPermissions)
    }

    package mutating func forgetEditor() { editor = LoomEditor() }

    package func isInString(_ source: String, at cursor: Int) -> Bool {
        let at = Self.clamped(cursor, source)
        return editor.isInString(source, at) ?? place(source, at).isInString
    }

    fileprivate static func clamped(_ cursor: Int, _ source: String) -> Int { max(0, min(cursor, source.utf16.count)) }

    package func completionEdit(for item: LoomCompletionItem, in _: String, prefix: NSRange) -> (NSRange, String) {
        item.edit.map { ($0.range, $0.text) } ?? (prefix, item.insert)
    }

    fileprivate func place(_ source: String, _ at: Int) -> LoomEditorPlace {
        var place = LoomEditorPlace(range: NSRange(location: at, length: 0))
        if var answer = editor.ask(self, source, place: at) { place.read(&answer) }
        editor.keep(place.isInString, source, at)
        return place
    }

    fileprivate func sections(_ source: String, _ query: String, _ filter: LoomBrowserFilter) -> [LoomBrowserSection] {
        var answer = editor.ask(self, source, search: (query, filter))
        return answer?.items { input in
            guard let title = input.text() else { return nil }
            let library = input.optionalText()
            guard let imported = input.byte(), let items = input.items(minimum: 32, { $0.docEntry() }) else { return nil }
            return LoomBrowserSection(title: title, libraryName: library, imported: imported != 0, items: items)
        } ?? []
    }

    func ranges(_ source: String, _ marks: [(line: Int, column: Int)]) -> [NSRange] { editor.ranges(self, source, marks) }

    fileprivate func signature(_ source: String, _ cursor: Int) -> String? {
        var answer = editor.ask(self, source, call: Self.clamped(cursor, source))
        return answer?.optionalText()
    }
}

public enum LoomFormatter {
    public static func format(_ source: String, indent: String = "    ") -> String { LoomEditor().format(source, indent) ?? source }
}

public enum LoomCompletion {
    public static func complete(_ source: String, cursor: Int, data: LoomCompletionData) -> (range: NSRange, items: [LoomCompletionItem]) {
        let place = data.place(source, LoomCompletionData.clamped(cursor, source))
        return (place.range, place.items)
    }

    public static func signature(_ source: String, cursor: Int, data: LoomCompletionData) -> String? { data.signature(source, cursor) }

    public static func signatureHelp(_ source: String, cursor: Int, data: LoomCompletionData) -> LoomSignatureHelp? {
        data.editor.help(data, source, LoomCompletionData.clamped(cursor, source))
    }

    public static func documentation(_ source: String, at cursor: Int, data: LoomCompletionData) -> (range: NSRange, doc: LoomDocEntry)? {
        data.editor.article(data, source, LoomCompletionData.clamped(cursor, source))
    }

    public static func browserSections(source: String, data: LoomCompletionData, query: String = "", filter: LoomBrowserFilter = .all) -> [LoomBrowserSection] {
        data.sections(source, query, filter)
    }

    package static func componentNames(_ source: String) -> [String] {
        let sections = browserSections(source: source, data: LoomCompletionData(libraries: []))
        return sections.first { $0.title == "This Document" }?.items.filter { $0.kind == .component }.map(\.name) ?? []
    }

    package static func isIdentScalar(_ scalar: Unicode.Scalar) -> Bool {
        CharacterSet.alphanumerics.contains(scalar) || scalar == "_"
    }

    static func identical(_ a: String, _ b: String) -> Bool {
        #if canImport(ObjectiveC)
        return LoomCompiler.identicalSource(a, b)
        #else
        return LoomText.identical(a, b)
        #endif
    }
}
