#if canImport(AppKit) && !LOOM_PORTABLE
import AppKit
#else
import Foundation
#endif
import LoomCompiler
import LoomCore
import LoomNavigation
@_spi(LoomTools) import LoomUI

public protocol LoomUndoing: AnyObject {
    var canUndo: Bool { get }
    var canRedo: Bool { get }
    func undo()
    func redo()
}

#if canImport(Darwin)
extension UndoManager: LoomUndoing {}
#endif

public final class LoomCodeEditorView: LoomHostView {
    private static let font = FontSpec(size: 12.5, weight: "regular", monospaced: true)
    private static let hoverDelay = 0.22
    private static let maximumCompletions = 300
    private static let partLength = 1 << 18

    public var onChange: ((String) -> Void)?
    public var onSave: (() -> Void)?
    public weak var fallbackUndoManager: LoomUndoing? { didSet { page.handle("own", [.bool(fallbackUndoManager != nil)]) } }
    public private(set) var language: Language = .loom
    public private(set) var text = ""
    public var isEditable = true { didSet { if isEditable != oldValue { page.handle("allow", [.bool(isEditable)]) } } }
    public var appliedText: String? { didSet { if let appliedText { send("mark", appliedText) } else { page.handle("mark", [.list([])]) } } }
    public var theme: LoomTheme? { didSet { wearTheme() } }

    let page: LoomApplicationPage
    #if LOOM_PORTABLE
    var view: LoomView! { page.view }
    #endif
    private(set) var isFocused = false
    var completionSource = CodeCompletionSource()
    private var ink = CodeEditorInk(isDark: false)
    private var offered: [LoomCompletionItem] = []
    private var hasRest = false
    private var aim: Int?
    private var pointer: CGPoint? { didSet { link(LoomPlatformView.input.modifiers) } }
    private var pendingHover: DispatchWorkItem?
    private var keys: LoomEventMonitor?

    public required init(frame: CGRect) {
        page = LoomApplicationPage(id: "code.editor", document: LoomPlans.codeEditor, context: LoomUIContext(theme: ink.theme(), localize: { $0 }), initialState: [:], frame: CGRect(origin: .zero, size: frame.size), trust: .app)
        super.init(frame: frame)
        page.platformView.backgroundToken = "editorBg"
        page.onEvent = { [weak self] name, values in self?.receive(name, values) }
        addSubview(page.platformView)
        page.startSources()
        page.platformView.onHostPrimaryPointer = { [weak self] event, point in event.type == .leftMouseDown && self?.jump(at: point, event.eventModifiers) == true }
        page.platformView.onHostPointerMove = { [weak self] point in self?.pointer = point }
        resize()
        page.handle("wear", [.bool(false), Self.colors(.light), Self.colors(.light), Self.colors(.dark)])
    }

    deinit { pendingHover?.cancel() }

    static var advance: CGFloat {
        let width = LoomTextMetrics.width("0000000000", font: font) / 10
        return width > 0 ? width : 7.5
    }

    private static func colors(_ theme: LoomTheme) -> Value {
        .record(LoomRecord(theme.colors.compactMapValues { color in
            guard let parts = color.components, parts.count >= 3 else { return nil }
            return .list((parts + [1]).prefix(4).map { .double(Double($0)) })
        }))
    }

    private func resize() {
        page.handle("resize", [.double(Double(bounds.width)), .double(Double(bounds.height)), .double(Double(Self.advance))])
    }

    #if LOOM_PORTABLE
    public override func frameSizeDidChange(from previous: CGSize) {
        super.frameSizeDidChange(from: previous)
        fit()
    }
    #else
    required init?(coder: NSCoder) { fatalError() }

    public override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        fit()
    }

    public override func flagsChanged(with event: NSEvent) {
        super.flagsChanged(with: event)
        link(event.eventModifiers)
    }

    public override func performKeyEquivalent(with event: NSEvent) -> Bool { takesShortcut(event) || super.performKeyEquivalent(with: event) }
    #endif

    private func fit() {
        page.platformView.frame = bounds
        resize()
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard window != nil else {
            completionSource.forgetScope()
            keys = nil
            page.handle("leave")
            return
        }
        #if LOOM_PORTABLE
        keys = LoomPortableInput.shared.monitor([.keyDown, .modifiersChanged]) { [weak self] event in
            guard event.eventKind == .modifiersChanged else { return self?.takesShortcut(event) == true }
            self?.link(event.eventModifiers)
            return false
        }
        #endif
        wearTheme()
    }

    public func setText(_ text: String, language: Language) {
        guard text != self.text || language != self.language else { return }
        (self.text, self.language) = (text, language)
        if language != .loom { completionSource.forgetScope() }
        send("open", text, [.string(language.rawValue)])
    }

    private func send(_ name: String, _ text: String, _ values: [Value] = []) {
        var rest = text.unicodeScalars[...]
        repeat {
            let part = rest.prefix(Self.partLength)
            rest = rest[part.endIndex...]
            page.handle(name, [.string(String(part)), .bool(rest.isEmpty)] + values)
        } while !rest.isEmpty
    }

    public func setDiagnostics(_ diagnostics: [LoomCodeDiagnostic]) {
        page.handle("diagnose", [.list(diagnostics.map { ["line": .int($0.line), "column": .int($0.column), "message": .string($0.message), "isError": .bool($0.isError)] })])
    }

    public func reveal(line: Int, column: Int) {
        page.handle("reveal", [.int(line), .int(column)])
        focus()
    }

    public func focus() { focus("code") }

    private func focus(_ id: String) {
        page.platformView.updateNow()
        page.platformView.focusField(id: id, selectAll: false)
        page.platformView.updateNow()
    }

    func completionChanged() { page.handle("know", [.list(completionSource.libraryNames.map(Value.string)), .list(completionSource.jsonItems.map(\.record))]) }

    public func insert(_ template: String, importing library: String? = nil) {
        guard isEditable else { return }
        focus()
        if let library, !library.isEmpty { page.handle("bring", [.string(library)]) }
        send("insert", template)
    }

    private func wearTheme() {
        let nearest = theme ?? sequence(first: superview) { $0?.superview }.lazy.compactMap { ($0 as? any LoomPageView)?.theme }.first
        let next = CodeEditorInk(isDark: nearest?.isDark ?? false)
        guard next != ink || theme != nil else { return }
        ink = next
        page.update(context: LoomUIContext(theme: ink.theme(), localize: { $0 }), themeOnly: true)
        page.handle("wear", [.bool(ink.isDark), Self.colors(theme ?? (ink.isDark ? .dark : .light)), Self.colors(.light), Self.colors(.dark)])
    }

    private func takesShortcut(_ event: LoomInputEvent) -> Bool {
        #if LOOM_PORTABLE
        guard isFocused || page.value(of: "finding") == .bool(true), let window, event.eventWindow === window else { return false }
        #else
        guard event.eventModifiers.contains(.command) || event.keyCode == 49 else { return false }
        guard let window, window.focusTarget === page.platformView || page.value(of: "finding") == .bool(true) else { return false }
        #endif
        return page.platformView.handleTaking("press", [.int(Int(event.keyCode)), event.eventModifiers.names])
    }

    private func receive(_ name: String, _ values: [Value]) {
        let first = values.first?.asInt ?? 0
        switch name {
        case "changed":
            let units = text.utf16
            let start = units.index(units.startIndex, offsetBy: first, limitedBy: units.endIndex) ?? units.endIndex
            let end = units.index(start, offsetBy: values[1].asInt ?? 0, limitedBy: units.endIndex) ?? units.endIndex
            text.replaceSubrange(start..<end, with: values[2].asString ?? "")
            let isFirst = !hasRest
            hasRest = values[3] == .bool(false)
            guard isFirst else { return }
            while hasRest, page.handle("rest") {}
            hasRest = false
            onChange?(text)
        #if LOOM_PORTABLE
        case "scroll": if view?.scroll(id: values.first?.asString ?? "", toOffset: values.last?.asDouble ?? 0, animated: false) == nil { page.handle("move", values) }
        #else
        case "scroll": page.handle("move", values)
        #endif
        case "focus": focus(values.first?.asString ?? "")
        case "focused": isFocused = values.first == .bool(true)
        case "save": onSave?()
        case "undo": fallbackUndoManager?.undo()
        case "redo": fallbackUndoManager?.redo()
        case "pass":
            page.platformView.passEvent()
        case "hovered": hover(values.first?.asInt)
        case "explain": showDocumentation(at: first)
        case "aim": aim = values.first?.asInt
        case "pictures": page.handle("draw", [.list((values.first?.asList ?? []).filter { LoomSymbolAvailability.isAvailable($0.asString ?? "") })])
        case "complete":
            let (range, items) = completions(text, cursor: first)
            offered = Array(items.prefix(Self.maximumCompletions))
            page.handle("complete", [.int(first), values.last ?? .null, .int(range.location), .int(range.length), .list(offered.map(\.record))])
        case "choose" where offered.indices.contains(first):
            let item = offered[first], prefix = NSRange(location: values[1].asInt ?? 0, length: values[2].asInt ?? 0)
            let (range, insert) = completion.completionEdit(for: item, in: text, prefix: prefix)
            page.handle("choose", [.int(range.location), .int(range.length), .string(insert), .bool(item.retriggerCompletion)])
        case "sign":
            let help = LoomCompletion.signatureHelp(text, cursor: first, data: indexedCompletion)
            page.handle("sign", [.int(first), help?.record ?? .null, .double(help?.width ?? 0)])
        default: break
        }
    }

    private func hover(_ offset: Int?) {
        pendingHover?.cancel()
        pendingHover = offset.map { offset in DispatchWorkItem { [weak self] in self?.page.handle("look", [.int(offset)]) } }
        pendingHover.map { DispatchQueue.main.asyncAfter(deadline: .now() + Self.hoverDelay, execute: $0) }
    }

    private func declaration(at point: CGPoint, _ held: LoomModifierFlags) -> (name: NSRange, declaration: NSRange?)? {
        guard !held.isDisjoint(with: [.command, .option]) else { return nil }
        page.handle("aim", [.double(Double(point.x)), .double(Double(point.y))])
        guard let aim, let (range, doc) = LoomCompletion.documentation(text, at: aim, data: indexedCompletion) else { return nil }
        if case let .document(place)? = doc.sourceLocation { return (range, place) }
        return (range, nil)
    }

    private func jump(at point: CGPoint, _ held: LoomModifierFlags) -> Bool {
        guard let name = declaration(at: point, held) else { return false }
        guard let place = name.declaration else { return true }
        page.handle("jump", [.int(place.location), .int(place.length)])
        focus()
        return true
    }

    private func link(_ held: LoomModifierFlags) {
        let name = pointer.flatMap { declaration(at: $0, held) }?.name
        page.handle("link", [.int(name?.location ?? 0), .int(name?.length ?? 0)])
    }

    func showDocumentation(at offset: Int) {
        guard language == .loom, let (range, doc) = LoomCompletion.documentation(text, at: offset, data: indexedCompletion) else { return }
        page.handle("document", [.int(range.location), .int(range.length), doc.record])
    }
}
