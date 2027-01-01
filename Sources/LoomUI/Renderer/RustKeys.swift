import Foundation
import LoomCore
import LoomSpelling

extension Screen {
    private(set) static var pressesRustField = false
    static var composesInRust: Bool { rustTypist != nil && RenderWindows.current.typing.field.shown.marked != nil }
    static var rustTypist: Screen? { RenderWindows.current.typing.typist.flatMap { $0.isRustTyping ? $0 : nil } }
    var typing: LoomTyping { RenderWindows.holding(self).typing }

    func publishRustField() {
        let typing = typing
        guard typing === RenderWindows.current.typing, typing.typist === self else { rustDragWindow = nil; return }
        guard let page = hostedPage?.handle, var answer = hostedPage?.observe([.string("editing")] + (rustDragWindow == nil ? [] : [.string("drag")])) else { return }
        guard !answer.isAtEnd else { rustDragWindow = nil; return leaveRustField() }
        guard let lease = answer.integer(8), let size = answer.count() else { return }
        if rustDragWindow != nil, answer.byte() != 1 { rustDragWindow = nil }
        guard let fieldID = answer.integer(8) else { return }
        let identity = Value.list([page, fieldID, lease].map { .int(Int(truncatingIfNeeded: $0)) })
        (typing.typesTime, typing.typesEntry, typing.typesCode) = (size == 12, size == 44, size == 48)
        let changed = identity != typing.field.identity, session = changed ? Self.nextSession() : typing.field.shown.session
        defer { if changed && typing.field.identity == identity { top.releaseKeys(); hostFocus?(rustFieldElement) } }
        if typing.typesTime || typing.typesEntry || typing.typesCode {
            let frame = answer.rect().map(placement.bounds) ?? .zero, caret = typing.typesCode ? UInt32(answer.count() ?? 0) : 0
            typing.field = (identity, RenderedField(session: session, isSecret: true, anchor: caret, caret: caret, frame: frame))
            return RenderWindows.current.publish(typing.field.shown)
        }
        guard let text = answer.text(), let secret = answer.count(), let anchor = answer.count(), let caret = answer.count(), let from = answer.count(), let to = answer.count(),
              let undo = answer.count(), let frame = answer.rect() else { return }
        let field = RenderedField(session: session, text: text, isSecret: secret != 0, anchor: UInt32(anchor), caret: UInt32(caret),
                                  marked: from == UInt32.max ? nil : UInt32(from)..<UInt32(to), frame: placement.bounds(frame))
        if let page = hostedPage, page.spelling?.session == session, page.spelling?.revision != nil {
            let last = typing.field.shown
            if last.anchor != field.anchor || last.caret != field.caret || last.marked != field.marked || !last.text.utf8.elementsEqual(text.utf8) {
                page.spelling?.revision = nil
            }
        }
        typing.field = (identity, field)
        RenderWindows.current.publish(field)
        trace(field, undo: undo)
    }

    private func askRustField(_ question: [Value]) -> LoomRustReader? { typing.field.identity.flatMap { hostedPage?.observe([.string("editing"), $0] + question) } }
    private static func editRange(_ range: Range<Int>) -> [Value] { [.int(range.lowerBound), .int(range.upperBound)] }

    public func caret(_ session: UInt32, _ range: Range<Int>?) -> CGRect? {
        let typing = RenderWindows.current.typing
        guard let typist = Self.rustTypist, session == typing.field.shown.session, range != nil || !typing.typesTime && !typing.typesEntry && !typing.typesCode,
              var answer = typist.askRustField(range.map(Self.editRange) ?? [.string("bounds")]) else { return nil }
        return answer.rect().map(typist.placement.bounds)
    }

    public func index(_ session: UInt32, _ p: CGPoint) -> Int? {
        let typing = RenderWindows.current.typing
        guard let typist = Self.rustTypist, session == typing.field.shown.session else { return nil }
        let p = typist.placement.inverse?.apply(p) ?? p
        guard var answer = typist.askRustField([.double(Double(p.x)), .double(Double(p.y)), .null]) else { return nil }
        return answer.count()
    }

    var asksRust: Bool { drawsRustPage && hostedPage != nil && hostFocusTarget == nil }

    @discardableResult
    func findRustField(_ target: Value, _ found: Int, reveals: Bool = true) -> Bool {
        let typing = typing
        if found == 0, typing.typist === self, let field = typing.field.identity?.asList?[1], field == target { return true }
        let last = Self.rustTypist
        takeRustKeys(except: self)
        typing.page = self
        guard sendRust([[.int(16), target, .int(found)]]) else { if last !== self { typing.page = nil }; return false }
        release(except: self)
        if reveals { sendRust([[.int(19)]]) }
        return true
    }

    private static weak var wantedInput: Element?
    private static var wantedInputLook = (selectAll: false, reveals: true)
    var waitsForInput: Bool { Self.wantedInput.map { e in !drawsRustPage && runtime.root.map { e.isShown(in: $0) } == true } == true }

    func forgetWantedInput() { Self.wantedInput = nil }

    @discardableResult
    func openInput(_ e: Element, selectAll: Bool = false, reveals: Bool = true) -> Bool {
        if !drawsRustPage, Self.wantedInput === e, !selectAll { return true }
        Self.wantedInput = nil
        if rustFieldElement === e, !selectAll { return true }
        top.closeEditMenus()
        if drawsRustPage, let id = hostedPage?.handles([e]).first?.id, findRustField(.int(id), selectAll ? 1 : 0, reveals: reveals) { return true }
        guard !e.style.disabled else { return false }
        (Self.wantedInput, Self.wantedInputLook) = (e, (selectAll, reveals))
        hostFocus?(e)
        redraw()
        return true
    }

    @discardableResult
    func pressInput(_ e: Element, _ p: CGPoint, clicks: Int, modifiers: UInt32) -> Bool {
        openInput(e) && pressRustField(p, clicks: clicks, modifiers: modifiers) && rustFieldElement === e
    }

    var typedField: RenderedField? { let typing = typing; return typing.typist === self && typing.field.identity != nil && !typing.typesTime ? typing.field.shown : nil }

    var menuField: Value? { typing.field.identity }

    func typedMenuField(_ identity: Value?) -> RenderedField? { let typing = typing; return typing.page === self && identity != nil && typing.field.identity == identity ? typing.field.shown : nil }

    func readiesEdits(_ e: Element, at p: CGPoint, placing: Bool) -> Bool {
        guard openInput(e), rustFieldElement === e, let shown = typedField else { return false }
        let index = placing ? self.index(shown.session, placement.apply(p)) : nil
        // A press on a selected letter keeps the selection, also past the middle of the last one.
        let selected = Int(min(shown.anchor, shown.caret))..<Int(max(shown.anchor, shown.caret))
        if placing, index.map(selected.contains) != true, selected.isEmpty || caret(shown.session, selected)?.contains(placement.apply(p)) != true { _ = pressRustField(p, clicks: 0, modifiers: 0) }
        return true
    }

    func landText(_ text: String, at p: CGPoint) -> Bool {
        guard drawsRustPage, hostedPage != nil else { return false }
        let last = Self.rustTypist
        takeRustKeys(except: self)
        typing.page = self
        painter.selection = nil
        guard sendRust([[.int(13), .string(text), .double(Double(p.x)), .double(Double(p.y))]], lands: true) else { if last !== self { typing.page = nil }; return false }
        release(except: self)
        return true
    }

    func checkSpelling(_ page: RustHostedPage) {
        guard let checker = Self.speller else { return }
        page.guessing?()
        let typing = typing
        let session = rustFieldElement.flatMap { Field.multiline($0) && !Field.secret($0) && !typing.field.shown.isSecret ? typing.field.shown.session : nil }
        let last = page.spelling, revision = checker.revision
        if (session != nil || last != nil) && (last?.revision != revision || last?.frame != page.frameRevision || last?.session != session) {
            let result = spell(checker, page, focused: session != nil)
            page.spelling = result.flags & 4 != 0 ? (page.frameRevision, result.flags & 2 != 0 || result.flags & 8 == 0 ? nil : revision, session) : nil
            if result.flags & 2 != 0 { painter.again(1.0 / 60) }
            if result.flags & 1 != 0 { _ = page.tick() }
        }
        if let wake = painter.wake { RenderWindows.current.wake(after: wake, reason: 106) }
    }

    func answerRustWishes() {
        if leavesRust { leaveRust() }
        if let wanted = wantedFocus, asksRust, hasKeyboard() {
            wantedFocus = nil
            if let id = wanted.id { findRustField(.string(id), wanted.selectAll ? 1 : 0) } else if !holdsKeyboard { findRustField(.string(""), 0, reveals: false) }
        }
        if let e = Self.wantedInput, asksRust, hasKeyboard(), fieldIsVisible(e), runtime.root.map({ e.isShown(in: $0) }) == true, let id = hostedPage?.handles([e]).first?.id {
            Self.wantedInput = nil
            findRustField(.int(id), Self.wantedInputLook.selectAll ? 1 : 0, reveals: Self.wantedInputLook.reveals)
        }
        guard !wantedShakes.isEmpty, let page = hostedPage else { return }
        let wanted = wantedShakes
        wantedShakes = []
        wakeHostedPage()
        for item in wanted {
            func shake(_ whole: Bool) { _ = page.tick([.list([.int(1), .string(item.id), .bool(whole)])]) }
            switch item.whole ? LoomShakeMotion.wholePlan(id: item.id, in: runtime.root, silent: item.silent) : LoomShakeMotion.plan(id: item.id, in: runtime.root, silent: item.silent) {
            case .none: continue
            case .beep: Self.beep()
            case .codeFieldEmptyCell: findRustField(.string(item.id), 2)
            case let .element(_, beep), let .whole(_, beep):
                shake(item.whole)
                if beep { Self.beep() }
            case let .input(found, silent):
                let localSecret = Field.secret(found) && rustFieldElement !== found
                shake(false)
                guard !silent else { continue }
                if !found.style.disabled, localSecret { _ = focus(found, selectAll: true) }
                else if rustFieldElement === found, let id = typing.field.identity?.asList?[1] { findRustField(id, 1) }
                Self.beep()
            }
        }
        redraw(199)
    }

    var rustCodeInput: (element: Element, field: RenderedField)? { let typing = typing; return typing.typesCode ? rustFieldElement.map { ($0, typing.field.shown) } : nil }

    var activeEditor: RenderedField? { let typing = typing; return typing.typist === self && typing.field.identity != nil && !typing.field.shown.isSecret ? typing.field.shown : nil }
    @_spi(LoomDesktop) public var editorSession: UInt32? { let typing = typing; return typing.typist === self && typing.field.identity != nil ? typing.field.shown.session : nil }
    var rustFieldElement: Element? { let typing = typing; return typing.page === self ? typing.field.identity.flatMap(runtime.editingField) : nil }

    func leaveRust() {
        leavesRust = false
        guard let typist = typing.typist, sequence(first: typist, next: \.enclosing).contains(where: { $0 === self }) else { return }
        takeRustKeys()
    }

    private var rustSelection: String? {
        guard Self.offerSelection != nil, let field = activeEditor, let range = fieldSelection, !range.isEmpty, range.upperBound <= field.text.utf16.count else { return nil }
        return (field.text as NSString).substring(with: NSRange(range))
    }

    func offerRustSelection(unless previous: String? = nil) {
        if let text = rustSelection, text != previous { Self.offerSelection?(text) }
    }

    func takeRustKeys(except current: Screen? = nil) {
        guard let typist = typing.typist, typist !== current else { return }
        typist.sendRust([[.int(16), .int(-1)]])
        typist.leaveRustField()
    }

    func pressRustField(_ p: CGPoint, clicks: Int, modifiers: UInt32, enabled: Bool = true) -> Bool {
        Self.pressesRustField = false
        guard enabled, top.painter.menu == nil, parent != nil || CGRect(origin: .zero, size: size).contains(p), barHits(at: p) == nil, !hostKeepsFocus(at: p), child(p) == nil else { return false }
        takeRustKeys(except: self)
        guard drawsRustPage, hostedPage != nil else { return false }
        typing.page = self
        Self.pressesRustField = sendRust([[.int(16), .null, .double(Double(p.x)), .double(Double(p.y)), .int(clicks), .bool(modifiers & 1 != 0)]])
        if Self.pressesRustField { (wantedFocus, leavesRust) = (nil, false) }
        return Self.pressesRustField
    }

    func dragRustEntry(_ p: CGPoint, modifiers: UInt32) {
        let typing = typing
        guard Self.pressesRustField, typing.typesEntry, typing.typist === self else { return }
        sendRust([[.int(21), .double(Double(p.x)), .double(Double(p.y)), .bool(modifiers & 1 != 0)]])
    }

    private func leaveRustField() {
        let typing = typing, prior = typing.page
        typing.page = nil
        guard typing.field.identity != nil else { return }
        prior?.hostFocus?(nil)
        typing.field = (nil, RenderedField(session: typing.field.shown.session))
        if RenderWindows.holding(self) === RenderWindows.current { RenderWindows.current.publish(RenderedField(session: 0)) }
    }

    /// The document's handlers were asked here, so the page doesn't ask them again as it takes the key or the paste.
    private static let documentAsked: UInt32 = 1 << 30

    private func stays(in editor: Value?, unless taken: Bool) -> Bool {
        if wantedFocus != nil, !runtime.hasPendingChanges { answerRustWishes() }
        return !taken && wantedFocus == nil && typing.field.identity == editor
    }

    func rustKey(_ name: String, modifiers: UInt32, window: (() -> Bool)?, reserved: Bool = false) {
        let typing = typing, composing = typing.typist === self && typing.field.shown.marked != nil
        let held = typing.typist === self && top.keepsKey(name, modifiers: modifiers, session: typing.field.shown.session, marked: composing)
        guard let takes = reserved || focused == nil ? reserved : hostedPage?.focusTakes(name) else { return }
        let asks = !held && !takes
        let editor = typing.field.identity
        let taken = asks ? documentTakes(name, typedInto: rustFieldElement, modifiers: modifiers, window: window) : nil
        if asks, !stays(in: editor, unless: taken == true) { return }
        let dispatch = taken == nil ? 0 : Self.documentAsked
        let flags = [(1, 17), (2, 18), (4, 19), (16, 20)].reduce(UInt32(0)) { modifiers & $1.0 != 0 ? $0 | 1 << $1.1 : $0 }
        if name == "tab" {
            if typing.typist === self, typing.typesCode, sendRust([[.int(11), .string(name), .null, .int(Int(flags))]], modifiers: dispatch) { return }
            if composing { sendRust([[.int(15)]]) }
            let back = modifiers & 1 != 0
            if hostedPage?.observe([.string("tabBoundary"), .bool(back)])?.firstFlag == true, handOverTab(back: back) { return }
            takeRustKeys(except: self)
            typing.page = self
            sendRust([[.int(5), .bool(!back)], [.int(19)]])
            sendRust([[.int(15)]], followsTab: true)
            if let focused { hostFocus?(focused) }
            return
        }
        if typing.typist === self, typing.field.identity != nil {
            if let pressed, let e = rustFieldElement, let key = FieldTexts.key(e), name != "enter" || modifiers & 5 == 0 || !LoomFieldStep.takesLines(e),
               pressed(key.name, name, fieldSelection ?? 0..<0) { return }
            let before = rustSelection, hostBusy = name == "enter" && hosting.map { $0.parent.isBusy($0.element) } == true
            sendRust([[.int(11), .string(name), name.count == 1 ? .string(name) : .null, .int(Int(flags) | (hostBusy ? 1 << 31 : 0))]], modifiers: dispatch)
            return offerRustSelection(unless: before)
        }
        if !takes { return page(name, back: modifiers & 1 != 0, repeats: modifiers & 32 != 0) }
        if let frame = focusRing?.frame { menuPoint = CGPoint(x: frame.midX, y: frame.midY) }
        sendRust([[.int(4), .string(name), .bool(modifiers & 32 != 0)]], modifiers: flags)
    }

    func rustEdit(_ kind: UInt32, session: UInt32, range: Range<Int>?, text: String, selected: Range<Int>?) {
        let typing = typing
        guard typing.typist === self, let editor = typing.field.identity, session == 0 || session == typing.field.shown.session else { return }
        let place = range.map(Self.editRange) ?? []
        var selected = selected
        if kind == 1, top.painter.menu != nil {
            let shown = typing.field.shown, isSame = range.map { $0.upperBound <= shown.text.utf16.count && (shown.text as NSString).substring(with: NSRange($0)) == text } == true
            if !isSame { top.closeEditMenus() } else if selected == nil, let range {
                let ends = [shown.anchor, shown.caret].map { max(0, Int($0) - range.lowerBound) }
                selected = min(ends[0], ends[1])..<max(ends[0], ends[1])
            }
        }
        switch kind {
        case 0: sendRust([[.int(12), .string(text)] + place])
        case 1: sendRust([[.int(14), .string(text)] + place + (selected.map(Self.editRange) ?? Array(repeating: .int(text.utf16.count), count: 2))])
        case 2: sendRust([[.int(15)]])
        case 3: sendRust([[.int(18)] + place])
        case 4:
            var taken: Bool? = nil
            if runtime.hasHandler("paste"), var target = askRustField([.string("paste")]), let id = target.text(), let secret = target.byte() {
                taken = offers("paste", [.string(id), .string(secret == 0 ? text : "")], directInput: false)
                if !stays(in: editor, unless: taken == true) { return }
            }
            sendRust([[.int(13), .string(text)]], modifiers: taken == nil ? 0 : Self.documentAsked)
        default: break
        }
    }

    @discardableResult
    private func sendRust(_ events: [[Value]], modifiers: UInt32 = 0, followsTab: Bool = false, lands: Bool = false) -> Bool {
        defer { redraw(200) }
        let edit = !followsTab && !lands && events.first?.first?.asInt.map { (11...15).contains($0) || $0 == 18 || $0 == 21 } == true
        let answer = hostedPage?.send(events, at: .zero, modifiers: modifiers, editor: edit ? typing.field.identity : nil, activation: hostActivation)
        top.readEditMenu()
        guard let data = answer, data.count > 4, events.first?.first != .int(5) else { return false }
        return receiveRust(data, at: 4)
    }

    func receiveRust(_ data: [UInt8], at offset: Int) -> Bool {
        var answer = LoomRustReader(data, start: offset)
        let typing = typing
        guard let flags = answer.byte() else { return false }
        rustDragWindow = nil
        let secret = typing.field.shown.isSecret ? rustFieldElement.flatMap { $0.style.secretField.isEmpty ? nil : $0 } : nil
        if let secret, let text = hostedPage?.secretText(secret.style.secretField) { painter.texts[.secret(secret.style.secretField)] = text }
        if flags & 2 != 0, let text = answer.text(), offset != 4 { _ = Self.copyVisible(text) }
        if flags & 64 != 0 { Self.beep() }
        if flags & 8 != 0 { leaveRustField() } else { publishRustField() }
        if flags & 4 != 0, answer.count() == nil || answer.text() == nil { return false }
        if flags & 128 != 0, let name = answer.text(), let text = answer.text() {
            painter.texts.hear(text, from: name)
            typed?(name, text, Int(typing.field.shown.caret))
        }
        if let secret, flags & 32 != 0, let count = answer.count() {
            for _ in 0..<count {
                guard answer.count() != nil, let kind = answer.byte(), let value = answer.value() else { return false }
                if kind == 1, !secret.style.disabled, !isBusy(secret), let text = value.asString { submitSecret(secret.style.secretField, text) }
            }
        }
        if flags & 16 != 0, let secret, secret.kind != .codeField { submit(secret, painter.texts.text(secret)) }
        else if flags & 16 != 0 { returned?() }
        return flags & 1 != 0
    }
}
