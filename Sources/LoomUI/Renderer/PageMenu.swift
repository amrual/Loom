import Foundation
import LoomCore
import LoomGeometry
import CLoomBridge
import LoomBridge
import LoomSpelling
import LoomUI

struct PageMenu {
    final class Panel: Sendable {}

    struct Row {
        let title: String
        let frame: CGRect
        let enabled, selected: Bool
    }

    struct Choice {
        let command: LoomEditCommand
        let range: Range<Int>?, word: String

        static func take(from data: inout [UInt8]) -> Choice? {
            guard data.starts(with: "LPM1".utf8) else { return nil }
            var reader = LoomRustReader(data, start: 4)
            guard let code = reader.byte(), let guess = reader.text(), let has = reader.byte() else { return nil }
            var length = 10 + guess.utf8.count, range: Range<Int>?, word = ""
            if has != 0 {
                guard let text = reader.text(), let from = reader.count(), let to = reader.count(), from <= to else { return nil }
                (range, word, length) = (from..<to, text, length + 12 + text.utf8.count)
            }
            data.removeFirst(min(length, data.count))
            let commands = LoomEditCommand.editing + [.copyLink, .guess(guess), .noGuesses, .ignoreSpelling, .learnSpelling]
            return Int(code) < commands.count ? Choice(command: commands[Int(code)], range: range, word: word) : nil
        }
    }

    let panel = Panel()
    weak var owner: Screen?
    var copied: String?
    var typed: Value?
    var rows: [Row] = []

    var isReady: Bool { rows.contains(where: \.enabled) }
    var frame: CGRect { rows.reduce(CGRect.null) { $0.union($1.frame) }.insetBy(dx: -5, dy: -5) }
}

extension Screen {
    var top: Screen { enclosing?.top ?? self }

    public func makeWay() {
        settlePress()
        hideTooltips()
        closeEditMenus()
    }

    func closeStaleMenu() {
        let active = Screen.isWindowActive(), left = wasActive && !active
        wasActive = active
        if left {
            closeEditMenus()
            cancelTabs()
        }
        if let menu = painter.menu, menu.owner.map(contains) != true { closeEditMenus() }
    }

    private func cancelTabs() {
        _ = cancelTabSelection()
        nestedScreens.forEach { $0.cancelTabs() }
    }

    func closeEditMenus() {
        let top = self.top
        top.readEditMenu()
        guard top.painter.menu != nil else { return }
        top.painter.menu = nil
        _ = top.hostedPage?.send([[.int(11), .string("escape"), .null, .int(0)]], at: .zero, modifiers: 0)
        requestHostFrame(162)
    }

    func closeOwnMenu() {
        if openMenu != nil { closeEditMenus() }
    }

    private func contains(_ screen: Screen) -> Bool { screen === self || nestedScreens.contains { $0.contains(screen) } }

    @discardableResult
    func showEditMenu(_ menu: PageMenu, at p: CGPoint, link: Bool? = nil, correction: Value = .null) -> Bool {
        let top = self.top
        var field = Value.null
        if top !== self, link == nil {
            guard let handle = hostedPage?.handle else { return false }
            field = .list([.int(Int(truncatingIfNeeded: handle)), .null])
        }
        var menu = menu
        menu.owner = self
        let row: [Value] = [.int(30), link.map(Value.bool) ?? field, .double(Double(p.x)), .double(Double(p.y)),
                            correction]
        guard top.hostedPage?.send([row], at: .zero, modifiers: 0) != nil else { return false }
        top.painter.menu = menu
        top.readEditMenu()
        requestHostFrame(200)
        return top.painter.menu != nil
    }

    func tellEditMenu(_ event: [Value]) {
        let top = self.top
        guard let menu = top.painter.menu else { return }
        _ = top.hostedPage?.send([event], at: .zero, modifiers: 0)
        let choice = top.hostedPage?.takeEditChoice()
        top.readEditMenu()
        if let choice { menu.owner?.choose(choice, of: menu) }
        requestHostFrame(213)
    }

    func readEditMenu() {
        guard painter.menu != nil else { return }
        var rows: [PageMenu.Row] = []
        if var reply = hostedPage?.observe([.string("editing"), .string("editMenu")]), let count = reply.count() {
            for _ in 0..<count {
                guard let title = reply.text(), let frame = reply.rect(), let enabled = reply.byte(), let selected = reply.byte() else { break }
                rows.append(PageMenu.Row(title: title, frame: frame, enabled: enabled != 0, selected: selected != 0))
            }
        }
        if rows.isEmpty { painter.menu = nil } else { painter.menu?.rows = rows }
    }

    func choose(_ choice: PageMenu.Choice, of menu: PageMenu) {
        if let copied = menu.copied { return _ = copy(copied, ofSelection: ownSelectedText == copied) }
        guard allowsKeys, asksRust, let shown = typedMenuField(menu.typed) else { return }
        if shown.isSecret, choice.command == .cut || choice.command == .copy { return }
        if let range = choice.range, choose(choice.command, range: range, word: choice.word) { return }
        switch choice.command {
        case .undo: rustKey("z", modifiers: 18, window: nil)
        case .redo: rustKey("z", modifiers: 19, window: nil)
        case .cut: rustKey("x", modifiers: 18, window: nil)
        case .copy, .copyLink: rustKey("c", modifiers: 18, window: nil)
        case .paste: RenderWindows.current.paste()
        case .delete: rustKey("delete", modifiers: 0, window: nil)
        case .selectAll: rustKey("a", modifiers: 18, window: nil)
        case .guess, .noGuesses, .ignoreSpelling, .learnSpelling: break
        }
    }
}

extension Screen {
    func spell(_ checker: LoomSpellingChecker, _ page: RustHostedPage, focused: Bool, at offset: Int? = nil) -> (start: Int, end: Int, flags: UInt8, word: LoomBridgeObject?) {
        checker.spell { speller, rev, waits in
            guard var r = page.observe([.string("pageSpell"), .int(Int(truncatingIfNeeded: speller)), .int(rev), .bool(waits), .bool(focused), offset.map(Value.int) ?? .null]),
                  let next = r.integer(8), let start = r.integer(8), let end = r.integer(8), let flags = r.byte(), let word = r.integer(8) else { return (0, (0, 0, 0, nil)) }
            return (Int(next), (Int(start), Int(end), flags, word != 0 ? try? LoomBridgeObject(LoomBridgeAnswer(id: word, length: 0, state: LOOM_BRIDGE_DONE)) : nil))
        }
    }

    func spellingMenu(_ e: Element, over offset: Int?, at p: CGPoint) -> Bool {
        guard let speller = Self.speller, let page = hostedPage, rustFieldElement === e, let shown = activeEditor else { return false }
        let result = spell(speller, page, focused: true, at: offset ?? Int(max(shown.anchor, shown.caret)))
        if result.flags & 2 != 0 { page.spelling?.revision = nil }
        if result.flags & 1 != 0 { _ = page.tick() }
        guard result.start < result.end, result.end <= shown.text.utf16.count, let proposal = result.word else { return false }
        let range = result.start..<result.end, word = (shown.text as NSString).substring(with: NSRange(range))
        let menu = PageMenu(typed: menuField)
        let ask = { (guesses: Value) -> Value in .list([.string(word), .int(range.lowerBound), .int(range.upperBound), guesses]) }
        guard showEditMenu(menu, at: p, correction: ask(.null)) else { return false }
        page.guessing = { [weak self, weak page, weak panel = menu.panel] in
            guard let self, let page else { return }
            guard let panel, self.openMenu?.panel === panel else { return page.guessing = nil }
            guard let found = speller.guesses(Array(word.utf16), { speller in proposal.use { loom_editor_correction(0, $0, speller, 0, 0, 0) } }) else { return self.painter.again(1.0 / 60) }
            page.guessing = nil
            let guesses = found.dropFirst().prefix(TextEditorMenuPolicy.maxSpellingGuesses)
            RenderWindows.holding(self.top).perform {
                self.showEditMenu(menu, at: p, correction: ask(.list(guesses.map(Value.string))))
            }
        }
        return true
    }

    func choose(_ command: LoomEditCommand, range: Range<Int>, word: String) -> Bool {
        guard let speller = Self.speller, let shown = activeEditor, range.upperBound <= shown.text.utf16.count,
              (shown.text as NSString).substring(with: NSRange(range)) == word else { return false }
        switch command {
        case let .guess(guess): Self.rustTypist?.rustEdit(0, session: shown.session, range: range, text: guess, selected: nil)
        case .ignoreSpelling: speller.ignore(word)
        case .learnSpelling: speller.learn(word)
        default: return false
        }
        return true
    }
}
