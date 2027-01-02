import AppKit
import CLoomBridge
import LoomBridge
import LoomCore

extension LoomTextKitEditor {
    var documentTag: Int {
        if let spellDocumentTag { return spellDocumentTag }
        let tag = NSSpellChecker.uniqueSpellDocumentTag()
        spellDocumentTag = tag
        return tag
    }

    @objc func applySpellingGuess(_ sender: Any?) {
        if let choice = choice(sender) { apply(choice) }
    }

    @objc func ignoreSpelling(_ sender: Any?) {
        guard let word = chosenWord(sender) else { return }
        NSSpellChecker.shared.ignoreWord(word, inSpellDocumentWithTag: documentTag)
        checkTextNow()
    }

    @objc func learnSpelling(_ sender: Any?) {
        guard let word = chosenWord(sender) else { return }
        NSSpellChecker.shared.learnWord(word)
        checkTextNow()
    }

    @objc func changeSpelling(_ sender: Any?) {
        guard isEditable, selection.length > 0, let source = sender as? NSObject, source.responds(to: NSSelectorFromString("selectedCell")),
              let replacement = source.value(forKeyPath: "selectedCell.stringValue") as? String, !replacement.isEmpty else { return }
        _ = replace(selection, keepingStyleIn: replacement)
    }

    @objc func lookUpInDictionary(_ sender: Any?) {
        _ = lookUp(sender)
    }

    private func choice(_ sender: Any?) -> TextEditorSpellingChoice? {
        (sender as? NSMenuItem)?.representedObject as? TextEditorSpellingChoice
    }

    private func chosenWord(_ sender: Any?) -> String? {
        if let choice = choice(sender) { return choice.word }
        return selection.length > 0 ? characters.substring(with: selection) : nil
    }

    func lookUp(_ sender: Any?) -> Bool {
        guard let view else { return false }
        let range = choice(sender)?.range ?? (selection.length > 0 ? selection : wordRange(at: head))
        guard range.length > 0, NSMaxRange(range) <= length else { return false }
        guard let place = lines.places(range).segments.first else { return false }
        let baseline = CGPoint(x: place.bounds.minX + textInset.width, y: place.baseline + textOriginY)
        view.showDefinition(for: textStorage.attributedSubstring(from: range), at: baseline)
        return true
    }
}

extension LoomTextKitEditor: NSTextStorageDelegate {
    public func textStorage(_ textStorage: NSTextStorage, didProcessEditing editedMask: NSTextStorageEditActions, range editedRange: NSRange, changeInLength delta: Int) {
        processEdit(range: editedRange, delta: delta, characters: editedMask.contains(.editedCharacters), attributes: editedMask.contains(.editedAttributes)) {
            onProcessEditing?(editedMask, editedRange, delta)
        }
    }
}

extension LoomTextKitEditor {
    static let stockMenuTitles: [String: String] = {
        var titles: [String: String] = [:]
        func collect(_ menu: NSMenu) {
            for item in menu.items {
                if let submenu = item.submenu {
                    if let first = submenu.items.first(where: { $0.action != nil }), let action = first.action {
                        titles["menu:" + NSStringFromSelector(action)] = item.title
                    }
                    collect(submenu)
                } else if let action = item.action {
                    titles[NSStringFromSelector(action)] = titles[NSStringFromSelector(action)] ?? item.title
                }
            }
        }
        if let menu = NSTextView.defaultMenu { collect(menu) }
        return titles
    }()

    static let appKitBundle = Bundle(identifier: "com.apple.AppKit")
    static var speech: NSSpeechSynthesizer?

    static func stockTitle(_ key: String, _ fallback: String) -> String {
        stockMenuTitles[key] ?? fallback
    }

    static func lookUpTitle(_ word: String) -> String {
        let format = appKitBundle?.localizedString(forKey: "Look Up \u{201C}%@\u{201D}", value: "Look Up \u{201C}%@\u{201D}", table: "MenuCommands") ?? "Look Up \u{201C}%@\u{201D}"
        return String(format: format, word)
    }

    public func standardMenu(for event: NSEvent?) -> NSMenu {
        let point = event.flatMap { event in view.map { $0.convert(event.locationInWindow, from: nil) } }
        let choices = self.menu(at: point) { spellingGuesses(textStorage.string, $0, documentTag) }
        let menu = NSMenu()
        Self.addItems(to: menu, target: self, misspelling: choices.misspelling, lookup: choices.lookUp)
        return menu
    }

    static func addItems(to menu: NSMenu, target: AnyObject, misspelling: LoomMisspelling?, lookup: TextEditorSpellingChoice? = nil) {
        let editor = target as? LoomTextKitEditor
        var share = false
        if #available(macOS 13.0, *), let editor { share = editor.selection.length > 0 }
        var packet = TextEditorPacket()
        packet.byte(8)
        packet.flag(misspelling != nil)
        packet.count(misspelling?.guesses.count ?? 0)
        packet.flag(lookup != nil)
        packet.flag(share)
        packet.flag(editor == nil)
        guard let bytes = try? loom_editor_lay(0, packet.bytes, packet.bytes.count).bytes() else { return }
        var reader = LoomRustReader(bytes)
        let titles = editor?.textCheckingMenuTitles ?? TextCheckingMenuTitles()
        func item() -> NSMenuItem? {
            guard let kind = reader.byte() else { return nil }
            switch kind {
            case 0: return .separator()
            case 1:
                guard let title = reader.text(), let action = reader.text(), let setting = reader.byte() else { return nil }
                let command = NSMenuItem(title: stockTitle(action, title), action: NSSelectorFromString(action), keyEquivalent: "")
                if let editor, let toggle = LoomEditorChecking(rawValue: UInt32(setting)), let key = checkingSetting(toggle) {
                    command.state = editor[keyPath: key] ? .on : .off
                }
                return command
            case 2:
                guard let fallback = reader.text(), let action = reader.text(), let count = reader.count() else { return nil }
                let title = stockTitle("menu:" + action, fallback)
                let parent = NSMenuItem(title: title, action: nil, keyEquivalent: "")
                let submenu = NSMenu(title: title)
                for _ in 0..<count {
                    guard let child = item() else { return nil }
                    submenu.addItem(child)
                }
                parent.submenu = submenu
                return parent
            case 3:
                guard #available(macOS 13.0, *), let editor else { return nil }
                return NSSharingServicePicker(items: [editor.plainString(in: editor.selection)]).standardShareMenuItem
            case 4:
                let note = NSMenuItem(title: titles.noGuesses, action: nil, keyEquivalent: "")
                note.isEnabled = false
                return note
            default:
                guard let action = reader.text() else { return nil }
                let title: String, choice: TextEditorSpellingChoice
                if kind == 5, let lookup {
                    title = lookUpTitle(lookup.word)
                    choice = lookup
                } else if let misspelling {
                    let index = Int(kind) - 8
                    let replacement = misspelling.guesses.indices.contains(index) ? misspelling.guesses[index] : nil
                    title = replacement ?? (kind == 6 ? titles.ignoreSpelling : titles.learnSpelling)
                    choice = TextEditorSpellingChoice(range: misspelling.range, word: misspelling.word, replacement: replacement)
                } else { return nil }
                let command = NSMenuItem(title: title, action: NSSelectorFromString(action), keyEquivalent: "")
                (command.target, command.representedObject) = (target, choice)
                return command
            }
        }
        while let command = item() { menu.addItem(command) }
    }
}
