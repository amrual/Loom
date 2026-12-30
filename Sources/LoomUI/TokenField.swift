import AppKit
import LoomCore
import LoomCoreAnimationCA

struct LoomTokenPerson: Equatable {
    let id: Int64
    let occurrence: Int
    let title: String
    let frame: CGRect
    let chosen: Bool
}

struct LoomTokenReply {
    var enabled = true, focused = false, showsPlaceholder = false, scrolls = false, shakes: UInt32 = 0
    var editor = CGRect.zero, visible = CGRect.zero, text = "", people: [LoomTokenPerson] = []

    init() {}

    init?(_ reply: inout LoomRustReader) {
        guard let flags = reply.byte(), let shakes = reply.integer(4), let editor = reply.rect(), let visible = reply.rect(),
              reply.double() != nil, let text = reply.text(), let count = reply.count() else { return nil }
        (enabled, focused, showsPlaceholder, scrolls) = (flags & 1 != 0, flags & 2 != 0, flags & 4 != 0, flags & 8 != 0)
        (self.shakes, self.editor, self.visible, self.text) = (UInt32(shakes), editor, visible, text)
        var seen: [Int64: Int] = [:]
        for _ in 0..<count {
            guard let raw = reply.integer(8), let title = reply.text(), let frame = reply.rect(), let marks = reply.byte() else { return nil }
            let id = Int64(bitPattern: raw)
            people.append(LoomTokenPerson(id: id, occurrence: seen[id, default: 0], title: title, frame: frame, chosen: marks & 1 != 0))
            seen[id, default: 0] += 1
        }
    }
}

final class LoomTokenFieldControl: NSObject, LoomHostProvider, LoomFocusProvider, LoomHostFramedControl, NSTextViewDelegate {
    let input = LoomSingleLineEditor.make()
    private let editor = LoomSingleLineEditor()
    weak var view: LoomView?
    private weak var element: Element?
    private(set) var state = LoomTokenReply()
    private var frame = CGRect.zero
    private var caret = LoomTokenCaret()
    private var inputClip: CALayer?
    private var spoken: [LoomTokenAccessibility] = []
    private var placeholder = ""
    private var sending = false
    var onSubmit: ((String) -> Void)?
    var onCommand: ((Selector) -> Bool)?

    var nativeHost: LoomHost { input }
    var focusTarget: LoomFocusTarget? { input }
    private var holdsResponder: Bool { input.window?.firstResponder === input }

    init(_ element: Element) {
        self.element = element
        super.init()
        input.delegate = self
        input.textContainer?.widthTracksTextView = false
        input.clipsToBounds = true
        editor.onBecome = { [weak self] in self?.whenIdle { $0.joinPage() } }
        editor.onResign = { [weak self] in self?.whenIdle { $0.leavePage() } }
        editor.bind(input)
    }

    func update(_ element: Element, theme: LoomTheme, animated: Bool) {
        self.element = element
        let color = theme.color(element.style.foreground, default: "text").native
        input.font = .systemFont(ofSize: 13)
        input.textColor = color
        input.insertionPointColor = color
        placeholder = element.style.placeholder
        input.setAccessibilityLabel(element.style.accessibilityLabel.isEmpty ? placeholder : element.style.accessibilityLabel)
        refresh()
    }

    func shake() {}

    func slotChanged(_ frame: CGRect) {
        self.frame = frame
        place()
    }

    private func whenIdle(_ body: @escaping (LoomTokenFieldControl) -> Void) {
        view?.rustPage?.whenIdle { [weak self] in
            if let self { body(self) }
        }
    }

    private var identity: Value? { element.flatMap { view?.rustPage?.identity(of: $0) } }

    private func ask() -> LoomTokenReply? {
        guard let identity, var reply = view?.rustPage?.observe([.string("tokenField"), identity]) else { return nil }
        return LoomTokenReply(&reply)
    }

    func refresh() {
        guard let next = ask() else { return }
        let last = state
        state = next
        input.isEditable = next.enabled
        input.isSelectable = next.enabled
        if !input.hasMarkedText(), input.string != next.text {
            input.string = next.text
            input.setSelectedRange(NSRange(location: (next.text as NSString).length, length: 0))
        }
        input.setAccessibilityPlaceholderValue(next.showsPlaceholder ? placeholder : nil)
        if next.shakes > last.shakes { LoomModalMorph.systemBeep() }
        place()
        if next.people.map(\.id) != last.people.map(\.id), let host = input.superview { NSAccessibility.post(element: host, notification: .layoutChanged) }
        guard !sending, let window = input.window else { return }
        if next.focused, next.enabled, !holdsResponder, view?.isPassivePreview == false {
            window.makeFirstResponder(input)
        } else if !next.focused || !next.enabled, holdsResponder {
            window.makeFirstResponder(nil)
        }
    }

    private func send(_ body: (LoomView) -> Void) {
        guard let view else { return }
        let was = sending
        sending = true
        view.flushingNativeChange { body(view) }
        sending = was
    }

    private func joinPage() {
        guard holdsResponder, let identity else { return }
        if ask()?.focused == false { send { $0.rustPage?.type([.int(16), identity, .int(0)]) } }
        refresh()
    }

    private func leavePage() {
        guard !holdsResponder, ask()?.focused == true else { return }
        send { $0.rustPage?.type([.int(16), .int(-1)]) }
    }

    private func write() {
        guard input.string != state.text, let element, let field = view?.rustPage?.inputLayer(element)?.editor else { return }
        state.text = input.string
        send { view in
            _ = view.runtime.pageSession?.accept([.string("writeField"), field, .string(input.string)])
            view.rustPage?.drawAgain()
        }
    }

    private func step(_ code: Int) -> Bool {
        let selection = input.selectedRange()
        var handled = false
        send { view in
            view.rustPage?.type([.int(18), .int(selection.location), .int(NSMaxRange(selection))])
            var reply = view.rustPage?.type([.int(11), .int(code), .null, .int(0)])
            handled = (reply?.byte() ?? 0) & 1 != 0
            view.rustPage?.drawAgain()
        }
        refresh()
        if handled, code == 124, !state.people.contains(where: \.chosen) {
            input.setSelectedRange(NSRange(location: (input.string as NSString).length, length: 0))
        }
        return handled
    }

    func textView(_ textView: NSTextView, shouldChangeTextIn affectedCharRange: NSRange, replacementString: String?) -> Bool {
        replacementString.flatMap(LoomSingleLine.joined)?.isEmpty != true
    }

    func textDidChange(_ notification: Notification) {
        LoomSingleLineEditor.normalize(input)
        revealCaret()
        write()
    }

    func textViewDidChangeSelection(_ notification: Notification) {
        if input.hasMarkedText() { write() }
        let previous = notification.userInfo?["NSOldSelectedCharacterRange"] as? NSRange
        caret.moved(from: previous, to: input.selectedRange())
        revealCaret()
    }

    func textView(_ textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        guard state.enabled else { return false }
        if onCommand?(commandSelector) == true { return true }
        let code: Int
        switch commandSelector {
        case #selector(NSResponder.moveLeft(_:)): code = 123
        case #selector(NSResponder.moveRight(_:)): code = 124
        case #selector(NSResponder.deleteBackward(_:)): code = 51
        case #selector(NSResponder.insertNewline(_:)): code = 36
        default: return false
        }
        return !input.hasMarkedText() && step(code)
    }

    private func place() {
        let target = state.editor.offsetBy(dx: frame.minX, dy: frame.minY)
        if input.frame != target { input.frame = target }
        revealCaret()
        guard state.visible != state.editor else {
            if inputClip != nil {
                input.layer?.mask = nil
                inputClip = nil
            }
            return
        }
        input.wantsLayer = true
        let clip = inputClip ?? CALayer()
        LoomLayerTransaction.still {
            clip.backgroundColor = CGColor(gray: 0, alpha: 1)
            clip.frame = state.visible.isEmpty ? .zero : state.visible.offsetBy(dx: -state.editor.minX, dy: -state.editor.minY)
        }
        if inputClip == nil {
            inputClip = clip
            input.layer?.mask = clip
        }
    }

    private func revealCaret() {
        guard let manager = input.layoutManager, let container = input.textContainer, let text = input.textStorage else { return }
        let width = input.frame.width, padding = container.lineFragmentPadding
        let length = LoomTokenCaret.lineWidth(text: text.size().width, visible: width, padding: padding)
        if container.size.width != length { container.size.width = length }
        let character = caret.character(in: input.selectedRange(), focused: holdsResponder, length: text.length)
        let glyphs = manager.glyphRange(forCharacterRange: character, actualCharacterRange: nil)
        let offset = LoomTokenCaret.offset(showing: manager.boundingRect(forGlyphRange: glyphs, in: container), padding: padding,
                                           from: -input.textContainerInset.width, visible: width, line: length)
        if input.textContainerInset.width != -offset { input.textContainerInset.width = -offset }
    }

    func person(_ place: LoomTokenAccessibility) -> LoomTokenPerson? {
        state.people.first { $0.id == place.id && $0.occurrence == place.occurrence }
    }

    func shownFrame(of person: LoomTokenPerson) -> CGRect {
        let shown = person.frame.offsetBy(dx: frame.minX, dy: frame.minY).intersection(frame)
        return shown.isNull || shown.isEmpty ? .zero : shown
    }

    func accessibilityChildren() -> [Any] {
        let parent = input.superview ?? view
        spoken = state.people.map { person in
            let element = spoken.first { $0.id == person.id && $0.occurrence == person.occurrence } ?? LoomTokenAccessibility(self, person)
            element.setAccessibilityParent(parent)
            return element
        }
        return spoken + [input]
    }

    func press(_ person: LoomTokenPerson) -> Bool {
        let shown = shownFrame(of: person)
        guard state.enabled, !shown.isEmpty, let view, let host = input.superview else { return false }
        let point = view.convert(CGPoint(x: shown.midX, y: shown.midY), from: host), window = view.convert(point, to: nil)
        guard view.rustPage?.pointer(0, at: point, window: window, flags: 0, extra: [.int(1)]) != nil else { return false }
        _ = view.rustPage?.pointer(1, at: point, window: window, flags: 0, extra: [.null, .bool(false)])
        refresh()
        return true
    }
}

final class LoomTokenAccessibility: NSAccessibilityElement {
    private(set) weak var field: LoomTokenFieldControl?
    let id: Int64
    let occurrence: Int

    init(_ field: LoomTokenFieldControl, _ person: LoomTokenPerson) {
        self.field = field
        (id, occurrence) = (person.id, person.occurrence)
        super.init()
        setAccessibilityRole(.button)
    }

    override func accessibilityLabel() -> String? { field?.person(self)?.title }
    override func isAccessibilitySelected() -> Bool { field?.person(self)?.chosen == true }
    override func accessibilityPerformPress() -> Bool { field.flatMap { field in field.person(self).map(field.press) } ?? false }

    override func accessibilityFrame() -> NSRect {
        guard let field, let host = field.input.superview, let person = field.person(self) else { return .zero }
        let shown = field.shownFrame(of: person)
        return shown.isEmpty ? .zero : NSAccessibility.screenRect(fromView: host, rect: shown)
    }
}
