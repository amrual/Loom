import Foundation
import LoomCompiler
@_spi(LoomTools) import LoomCore
@_spi(LoomTools) import LoomUI

public final class LoomDeveloperTools {
    public let root: URL?
    let registry: LoomLibraries
    let strings: [String: String]
    let profile: LoomHostProfile
    public let trust: LoomTrust
    private lazy var prelude = Result { [profile] in try LoomCompiler.PreparedPrelude(profile.prelude ?? "") }
    private lazy var icons = profile.iconTable.flatMap { try? LoomIconSet(bytes: Array($0)) }
    private lazy var themes: [(name: String, theme: LoomTheme)] =
        root.flatMap { [profile] root in profile.tooling.themeDirectory.map { LoomTheme.importThemes(from: root.appendingPathComponent($0)) } } ?? []

    public init(root: URL? = nil, libraries: [LoomLibrary] = [], profile: LoomHostProfile = .current, trust: LoomTrust = .app) {
        self.root = root
        self.profile = profile
        self.trust = trust
        registry = LoomPortableCheck.buildRegistry(profile: profile, libraries: libraries)
        strings = root.flatMap { root in profile.tooling.stringsPath.map { LoomPortableCheck.loadStrings(root.appendingPathComponent($0)) } } ?? [:]
    }

    /// The tests beside a screen or in a folder, run by the Rust runner with this program's functions.
    public func test(_ path: URL, filter: String? = nil, scenario selected: String? = nil, screenSource: String? = nil) throws -> LoomTestReport {
        var fields: [String: Any] = ["path": path.path]
        fields["filter"] = filter
        fields["scenario"] = selected
        return try testReport(fields, source: screenSource, registry: registry, trust: trust, prelude: nil, context: nil)
    }

    @_spi(LoomDesktop) public func fixtureRegistry(for screen: URL) throws -> LoomLibraries {
        try LoomPortableCheck.fixtureRegistry(for: screen, base: registry)
    }

    public static let standaloneTheme = LoomThemeVocabulary(colors: Array(LoomTheme.light.colors.keys) + Array(LoomTheme.dark.colors.keys),
                                                             fonts: Array(LoomTheme.light.fontSizes.keys) + Array(LoomTheme.dark.fontSizes.keys))

    var themeVocabulary: LoomThemeVocabulary? {
        themes.isEmpty && profile.name == LoomHostProfile.engine.name ? Self.standaloneTheme : nil
    }

    static func themeVocabulary(root: URL?, profile: LoomHostProfile) -> LoomThemeVocabulary? {
        guard profile.name == LoomHostProfile.engine.name else { return nil }
        let themes = root.flatMap { root in profile.tooling.themeDirectory.map { LoomTheme.importThemes(from: root.appendingPathComponent($0)) } } ?? []
        return themes.isEmpty ? Self.standaloneTheme : nil
    }

    func compile(_ file: URL, source: String? = nil, registry: LoomLibraries? = nil, localizationReferences: (([(key: String, line: Int)]) -> Void)? = nil,
                 warnings: ((CompileError) -> Void)? = nil) throws -> Document {
        try LoomPortableCheck.compileScreen(
            file, source: source, prelude: prelude.get(), registry: registry ?? self.registry, trust: trust,
            theme: themeVocabulary, performanceChecks: false, localizationReferences: localizationReferences, warnings: warnings
        )
    }

    func makeSession(_ document: Document, scenario: LoomScenario, registry: LoomLibraries? = nil,
                     diagnostics: LoomDiagnostics? = nil) throws -> LoomDeveloperSession {
        try LoomDeveloperSession(document, context: context(for: scenario), registry: registry ?? self.registry, scenario: scenario,
                                 diagnostics: diagnostics, recordCalls: true, trust: trust)
    }

    func context(for scenario: LoomScenario) -> LoomUIContext {
        let dark = scenario.theme == "dark"
        let names = dark ? ["dark", "night"] : ["light", "day"]
        var theme = themes.first { names.contains($0.name.lowercased()) }?.theme ?? (dark ? .dark : .light)
        if let icons { theme.icons = icons }
        let strings = self.strings
        return LoomUIContext(theme: theme, localize: { strings[$0] ?? $0 })
    }
}

final class LoomDeveloperSession {
    let view: LoomView
    private(set) var prepareMs = 0.0
    let test: LoomTestState
    var onEvent: ((String, [Value]) -> Void)?
    private let onFrame: ((LoomView) -> Void)?

    init(_ document: Document, context: LoomUIContext, registry: LoomLibraries, scenario: LoomScenario,
         diagnostics: LoomDiagnostics?, recordCalls: Bool, trust: LoomTrust = .app, frame overrideFrame: CGRect? = nil,
         trace: ((LoomView) throws -> Void)? = nil,
         onFrame: ((LoomView) -> Void)? = nil, willOpen: () -> Void = {}) throws {
        let start = ProcessInfo.processInfo.systemUptime
        self.onFrame = onFrame
        var context = context
        let baseLocalize = context.localize
        context.localize = { scenario.strings[$0]?.asString ?? baseLocalize($0) }
        test = try LoomTestState(scenario, for: document, registry: registry, recordCalls: recordCalls)
        context.libraries = test.libraries(registry, for: document)
        let frame = overrideFrame ?? CGRect(origin: .zero, size: test.size(for: document))
        let make = {
            LoomView(document: document, context: context, initialState: scenario.state, frame: frame,
                     trust: trust, startsSources: false, rendersInitially: false)
        }
        willOpen()
        view = diagnostics.map { $0.withRecording(make) } ?? make()
        view.userInterfaceLayoutDirection = scenario.direction == "rtl" ? .rightToLeft : .leftToRight
        view.shapesOffMain = false
        view.routesKeys = true
        view.onEmit = { [weak self] name, args in
            self?.test.record(name, args)
            self?.onEvent?(name, args)
        }
        test.installClocks(on: view.runtime)
        try trace?(view)
        view.runtime.activateSources()
        prepareMs = (ProcessInfo.processInfo.systemUptime - start) * 1000
        update()
    }

    var runtime: LoomRustSession { view.runtime }

    func update() {
        view.updateNow()
        onFrame?(view)
    }

    func settle() {
        RunLoop.current.run(mode: .default, before: Date.distantPast)
        update()
    }

    func element(_ id: String) -> Element? {
        let first = view.element(id: id)
        guard first?.frame.isEmpty == true else { return first }
        return view.elements(where: { $0.style.id == id && !$0.frame.isEmpty }, limit: 1).first ?? first
    }

    func scroll(_ element: Element, by distance: Double) {
        if element.kind == .hscroll { view.scroll(element, byX: distance) } else { view.scroll(element, by: distance) }
    }
}
