import Foundation
import LoomApp
import LoomCompiler
import LoomCore
@_spi(LoomTools) import LoomUI

public final class LoomPreviewPane: LoomHostView, LoomConsentSubject {
    private static let compileQueue = DispatchQueue(label: "LoomPreviewPane.compile", qos: .userInitiated)
    private static let minimumSide: CGFloat = 120
    private static let gateDocument = Result { try LoomCompiler.compile(EditorChromeDocuments.consentGate, trust: .app) }

    public private(set) var configuration: LoomEditorConfiguration
    public var preview: (any LoomPageView)? { page?.platformView }
    public var onChange: (() -> Void)?
    public var maxTreeRows = 400
    public var error: String? { session.error }
    public var blocked: (title: String, detail: String)? { session.blocked }
    public var events: [LoomPreviewEvent] { eventLog.events }
    public var maxEvents: Int {
        get { eventLog.maxEvents }
        set { eventLog.maxEvents = newValue }
    }
    public var source: String { session.source(fallback: configuration.source) }

    private let eventLog = LoomPreviewEventLog()
    private var session = LoomPreviewSessionState<EditorCompilation>(source: { $0.source })
    private var page: LoomApplicationPage?
    private var gate: LoomApplicationPage?
    var consentGate: (any LoomPageView)? { gate?.platformView }
    private var revision = 0
    private var pendingCompile: DispatchWorkItem?
    private var pendingNotify = false

    public init(configuration: LoomEditorConfiguration, frame: CGRect = CGRect(x: 0, y: 0, width: 480, height: 600)) {
        self.configuration = configuration
        super.init(frame: frame)
        prepareCanvas()
    }

    public required convenience init(frame: CGRect) {
        self.init(configuration: LoomEditorConfiguration(title: "", source: "", context: LoomUIContext(theme: .light, localize: { $0 })), frame: frame)
    }

    deinit { pendingCompile?.cancel() }

    private var isDark: Bool { configuration.context.theme.isDark }
    private var previewFrame: CGRect { CGRect(x: 0, y: 0, width: max(Self.minimumSide, bounds.width), height: max(Self.minimumSide, bounds.height)) }

#if LOOM_PORTABLE
    public override func frameSizeDidChange(from previous: CGSize) {
        super.frameSizeDidChange(from: previous)
        fillPane()
    }
#else
    required init?(coder: NSCoder) { nil }

    public override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        prepareCanvas()
        consentGate?.update(context: gateContext)
    }

    public override func setFrameSize(_ newSize: CGSize) {
        super.setFrameSize(newSize)
        fillPane()
    }
#endif

    private func fillPane() {
        preview?.frame = previewFrame
        consentGate?.frame = bounds
    }

    public func configure(_ configuration: LoomEditorConfiguration) {
        release()
        self.configuration = configuration
        prepareCanvas()
        eventLog.clear()
        update(source: configuration.source, immediately: true)
    }

    public func update(source text: String, immediately: Bool = false) {
        pendingCompile?.cancel()
        revision += 1
        let ticket = revision, configuration = configuration
        let work = DispatchWorkItem { [weak self] in
            let done = DispatchSemaphore(value: 0)
            let thread = Thread {
                let result = autoreleasepool { Result { try EditorCompilation(text, configuration: configuration) } }
                DispatchQueue.main.async {
                    guard let self, self.revision == ticket else { return }
                    self.pendingCompile = nil
                    self.apply(result)
                }
                done.signal()
            }
            thread.stackSize = 64 * 1024 * 1024
            thread.qualityOfService = .userInitiated
            thread.start()
            done.wait()
        }
        pendingCompile = work
        Self.compileQueue.asyncAfter(deadline: .now() + (immediately ? 0 : 0.12), execute: work)
    }

    func apply(_ result: Result<EditorCompilation, Error>) {
        switch result {
        case let .failure(error): session.fail(error)
        case let .success(compiled):
            let problem = configuration.validatesBeforePreview ? configuration.validate?(compiled.document) : nil
            let consent = problem == nil ? LoomEditorConsent.installed?.check(self, compiled.document, compiled.source) ?? .allowed : .allowed
            switch session.evaluate(compiled, validatesBeforePreview: configuration.validatesBeforePreview, preValidationError: problem, consent: consent) {
            case .show:
                do {
                    try show(compiled.document)
                    session.activate(compiled)
                    if !configuration.validatesBeforePreview, let problem = configuration.validate?(compiled.document) { throw LoomCompilation.Failure(message: problem) }
                } catch { fail(error) }
            case let .blocked(title, detail): block(title: title, detail: detail)
            case .error, .recompile: break
            }
        }
        onChange?()
    }

    private var previewContext: LoomUIContext {
        var context = configuration.context
        guard configuration.trust != .app else { return context }
        context.sandboxHost = .editorPreview
        (context.nativeControls, context.makeNativeControl, context.measureNativeControl) = ([], nil, nil)
        return context
    }

    private func fail(_ error: Error) {
        session.fail(error is PageFailure ? LoomCompilation.Failure(message: "the preview can't show this document") : error)
    }

    private func show(_ document: Document) throws {
        closeGate()
        let isTrusted = configuration.trust == .app
        if let page, let preview {
            var failure: PageFailure?
            page.onFailure = { failure = $0 }
            configuration.documentScope?.detach(preview.runtime)
            page.reload(context: previewContext, document: document)
            _ = configuration.documentScope?.attach(preview.runtime)
            if let failure { throw failure }
            return
        }
        let opened = LoomApplicationPage(id: LoomUIContext.SandboxHost.editorPreview.rawValue, document: document, context: previewContext, initialState: configuration.initialState,
                                         frame: previewFrame, images: isTrusted ? configuration.images : nil, media: isTrusted ? configuration.media : nil, trust: configuration.trust)
        guard let view = opened.platformView else { throw PageFailure(.refused, .open) }
        opened.onEvent = { [weak self] name, arguments in self?.record(name, arguments) }
        view.onUpdate = { [weak self] _ in self?.notifySoon() }
        _ = configuration.documentScope?.attach(view.runtime)
        page = opened
        addSubview(view)
        opened.startSources()
        view.updateNow()
    }

    private func block(title: String, detail: String) {
        stopPreview()
        if consentGate == nil { openGate() }
        consentGate?.runtime.set("title", .string(title))
        consentGate?.runtime.set("detail", .string(detail))
        consentGate?.updateNow()
    }

    private var gateContext: LoomUIContext {
#if LOOM_PORTABLE
        let theme = CodeEditorInk(isDark: isDark).theme()
#else
        let theme = EditorDesign.chromeTheme(dark: effectiveAppearance.loomIsDark)
#endif
        return LoomUIContext(theme: theme, localize: { $0 })
    }

    private func openGate() {
        guard let document = try? Self.gateDocument.get() else { return }
        let opened = LoomApplicationPage(id: "editor.consent", document: document, context: gateContext, initialState: [:], frame: bounds, trust: .app)
        guard let view = opened.platformView else { return }
        opened.onEvent = { [weak self] name, _ in
            if name == "review" { self?.reviewConsent() }
        }
        gate = opened
        addSubview(view)
    }

    private func closeGate() {
        consentGate?.removeFromSuperview()
        gate = nil
    }

    private func prepareCanvas() {
#if LOOM_PORTABLE
        backgroundColor = CodeEditorInk.color(EditorDesignPalette.canvasBackground(dark: isDark))
#else
        backgroundColor = EditorDesignPalette.canvasBackground(dark: effectiveAppearance.loomIsDark).color.cgColor
#endif
    }

    public func reviewConsent() {
        guard let pending = session.blockedCompilation, let consent = LoomEditorConsent.installed else { return }
        consent.review(self, pending.document, pending.source) { [weak self] in
            guard let self else { return }
            switch session.reviewConsent(pending) {
            case .show:
                do { try show(pending.document) } catch { fail(error) }
                onChange?()
            case .recompile: update(source: source, immediately: true)
            case .blocked, .error: break
            }
        }
    }

    private func record(_ name: String, _ arguments: [Value]) {
        let redactor = preview?.runtime.redactor()
        eventLog.append(name: name, arguments: arguments, redact: { redactor?.value($0) })
        notifySoon()
    }

    public func clearEvents() {
        eventLog.clear()
        onChange?()
    }

    private func notifySoon() {
        guard !pendingNotify else { return }
        pendingNotify = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { [weak self] in
            self?.pendingNotify = false
            self?.onChange?()
        }
    }

    public var stateSlots: [LoomPreviewStateSlot] {
        guard let preview, let compilation = session.compilation else { return [] }
        let redactor = preview.runtime.redactor()
        return compilation.document.state.map { slot in
            LoomPreviewStateSlot(name: slot.name, value: redactor.value(preview.runtime.value(of: slot.name) ?? .null).literal)
        }
    }

    public func setState(_ name: String, literal: String) throws {
        guard let preview, session.compilation?.document.state.contains(where: { $0.name == name }) == true,
              let value = try EditorCompilation.stateValue(literal, trust: configuration.trust) else { return }
        preview.runtime.set(name, value)
        preview.updateNow()
        onChange?()
    }

    public var treeRows: [LoomPreviewTreeRow] {
        (preview?.agentTree(limit: maxTreeRows, details: true, tokens: 64000) ?? []).enumerated().map { index, row in
            let frame = (row["frame"] as? [Int] ?? []).map { CGFloat($0) }
            return LoomPreviewTreeRow(index: index, depth: row["depth"] as? Int ?? 0, kind: row["kind"] as? String ?? "", identifier: row["id"] as? String ?? "",
                                      frame: frame.count == 4 ? CGRect(x: frame[0], y: frame[1], width: frame[2], height: frame[3]) : .zero, layers: 0,
                                      flags: row["offscreen"] != nil ? "offscreen" : row["visible"] as? Bool == false ? "hidden" : "")
        }
    }

    private func stopPreview() {
        if let preview {
            configuration.documentScope?.detach(preview.runtime)
            preview.runtime.stopSources()
            preview.runtime.cancelScheduledActions()
            preview.runtime.cancelPendingAwaits()
            preview.onUpdate = nil
            preview.removeFromSuperview()
        }
        page?.onEvent = nil
        page = nil
        session.stopPreview()
    }

    public func release() {
        pendingCompile?.cancel()
        pendingCompile = nil
        revision += 1
        closeGate()
        stopPreview()
        session.release()
    }
}
