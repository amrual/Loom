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

    public static let standaloneTheme = LoomThemeVocabulary(colors: Array(LoomTheme.light.colors.keys) + Array(LoomTheme.dark.colors.keys),
                                                             fonts: Array(LoomTheme.light.fontSizes.keys) + Array(LoomTheme.dark.fontSizes.keys))

    var themeVocabulary: LoomThemeVocabulary? {
        themes.isEmpty && profile.name == LoomHostProfile.engine.name ? Self.standaloneTheme : nil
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
    let view: LoomChromePage
    var shown: [UInt64: Element] = [:]
    private(set) var prepareMs = 0.0
    let test: LoomTestState
    private let onFrame: ((LoomChromePage) -> Void)?

    init(_ document: Document, context: LoomUIContext, registry: LoomLibraries, scenario: LoomScenario,
         diagnostics: LoomDiagnostics?, recordCalls: Bool, trust: LoomTrust = .app, frame overrideFrame: CGRect? = nil,
         trace: ((LoomChromePage) throws -> Void)? = nil,
         onFrame: ((LoomChromePage) -> Void)? = nil) throws {
        let start = ProcessInfo.processInfo.systemUptime
        self.onFrame = onFrame
        var context = context
        let baseLocalize = context.localize
        context.localize = { scenario.strings[$0]?.asString ?? baseLocalize($0) }
        test = try LoomTestState(scenario, for: document, registry: registry, recordCalls: recordCalls)
        context.libraries = test.libraries(registry, for: document)
        let frame = overrideFrame ?? CGRect(origin: .zero, size: test.size(for: document))
        #if !LOOM_PORTABLE
        guard trust == .app else { throw LoomToolError("Only app documents can open a direct page") }
        #endif
        let make: () -> LoomChromePage = {
            #if LOOM_PORTABLE
            LoomView(document: document, context: context, initialState: scenario.state, frame: frame,
                     trust: trust, startsSources: false, rendersInitially: false)
            #else
            LoomMacPageView.chrome(document, context: context, state: scenario.state, frame: frame, startsSources: false)
            #endif
        }
        view = diagnostics.map { $0.withRecording(make) } ?? make()
        view.userInterfaceLayoutDirection = scenario.direction == "rtl" ? .rightToLeft : .leftToRight
        #if LOOM_PORTABLE
        view.shapesOffMain = false
        view.routesKeys = true
        #endif
        view.onEmit = { [weak self] name, args in self?.test.record(name, args) }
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
}
