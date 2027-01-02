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
    private let preview: LoomApplicationPage?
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
        context.libraries = test.mocks.libraries(registry, document: document, responses: scenario.libraries)
        let frame = overrideFrame ?? CGRect(origin: .zero, size: test.size(for: document))
        var restricted: LoomApplicationPage?
        func make() throws -> LoomChromePage {
            if trust == .user, context.sandboxHost == .studioPreview {
                restricted = LoomApplicationPage(id: context.sandboxHost?.rawValue, document: document, context: context,
                                                 initialState: scenario.state, frame: frame, trust: .user)
                guard restricted?.page != nil, restricted?.platformView != nil else { throw LoomToolError("Cannot open restricted preview") }
            }
            #if LOOM_PORTABLE
            if let host = restricted?.view { return host }
            return LoomView(document: document, context: context, initialState: scenario.state, frame: frame,
                            trust: trust, startsSources: false, rendersInitially: false)
            #else
            if let host = restricted?.platformView { return host }
            guard trust == .app else { throw LoomToolError("Only app documents can open a direct page") }
            return LoomMacPageView.chrome(document, context: context, state: scenario.state, frame: frame, startsSources: false)
            #endif
        }
        view = try diagnostics?.withRecording(make) ?? make()
        preview = restricted
        view.userInterfaceLayoutDirection = scenario.direction == "rtl" ? .rightToLeft : .leftToRight
        #if LOOM_PORTABLE
        view.shapesOffMain = false
        view.routesKeys = true
        #endif
        test.install(on: view)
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
