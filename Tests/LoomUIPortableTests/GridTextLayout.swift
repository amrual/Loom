import Foundation
import LoomCore
@testable import LoomUI

final class GridTextLayout: TextEditorLines {
    static let cell = CGSize(width: 10, height: 20)

    override func given() -> TextEditorGiven? {
        let cell = Self.cell, columns = max(1, Int(width / cell.width)), length = text.length
        var lines: [TextEditorGiven.Line] = [], start = 0
        while start < length {
            var cells: [TextEditorGiven.Line.Cell] = [], end = start
            while end < length, end - start < columns, characters.character(at: end) != 10 {
                let letter = characters.rangeOfComposedCharacterSequence(at: end), x = CGFloat(end - start) * cell.width
                cells.append(.init(range: letter, minX: x, maxX: x + CGFloat(letter.length) * cell.width, isRightToLeft: false))
                end = NSMaxRange(letter)
            }
            let shown = CGFloat(end - start) * cell.width, rect = CGRect(x: 0, y: CGFloat(lines.count) * cell.height, width: width, height: cell.height)
            if end < length, characters.character(at: end) == 10 {
                cells.append(.init(range: NSRange(location: end, length: 1), minX: shown, maxX: max(shown, width), isRightToLeft: false))
                end += 1
            }
            lines.append(.init(range: NSRange(location: start, length: end - start), rect: rect, used: CGRect(x: 0, y: rect.minY, width: shown, height: cell.height), baseline: 15, cells: cells))
            start = end
        }
        let height = CGFloat(lines.count) * cell.height, widest = lines.map(\.used.width).max() ?? 0
        let opens = text.string.unicodeScalars.last.map(Self.lineBreaks.contains) ?? true
        return TextEditorGiven(used: CGRect(x: 0, y: 0, width: widest, height: height + (opens ? cell.height : 0)),
                               extra: opens ? CGRect(x: 0, y: height, width: width, height: cell.height) : .zero, lines: lines, heights: CGPoint(x: cell.height, y: cell.height))
    }
}

final class GridEditor: LoomTextEditor {
    let grid = GridTextLayout()
    var size = CGSize(width: 100, height: 100)
    var clipboard: NSAttributedString?
    var misspellings: [NSRange] = []
    var dashes: [NSRange] = []
    var dragged: String?
    var revealed: CGRect?
    private(set) var base: [TextEditorPaint] = []
    private(set) var caret: [TextEditorPaint] = []

    init(_ text: String = "", columns: Int = 10) {
        super.init(grid, history: TextEditorUndoStack(), attributes: [:])
        size.width = CGFloat(columns) * GridTextLayout.cell.width
        caretBlinkInterval = 0
        grid.onEdit = { [weak self] range, delta, characters, _ in self?.processEdit(range: range, delta: delta, characters: characters, attributes: false) }
        layout()
        setFocused(true)
        setAttributedText(NSAttributedString(string: text))
    }

    override var viewport: CGSize? { size }
    override var canPaste: Bool { clipboard != nil }

    override func writeCopy(_ text: NSAttributedString) -> Bool {
        clipboard = text
        return true
    }

    override func pastedText(rich: Bool) -> NSAttributedString? { clipboard }
    override func startDrag(_ range: NSRange, event: LoomInputEvent) { dragged = exportedText(in: range).string }
    override func revealInEnclosingView(_ rect: CGRect) { revealed = rect }

    override func checkingResults(in range: NSRange, spelling: Bool, grammar: Bool, typingAt _: Int?) -> [LoomTextCheckingSession.CheckResult] {
        misspellings.filter { NSIntersectionRange($0, range).length > 0 }.map { .spelling($0) }
    }

    override func substitutions(_ kinds: LoomTextCheckingSession.SubstitutionKinds, in range: NSRange) -> [LoomTextCheckingSession.SubstitutionCandidate] {
        kinds.contains(.dash) ? dashes.map { .init(kind: .dash, range: $0, replacement: "\u{2014}") } : []
    }

    override func display(_ base: [TextEditorPaint]?, caret: [TextEditorPaint], invalidating area: CGRect?) {
        if let base { self.base = base }
        self.caret = caret
    }

    func type(_ text: String) {
        for character in text { insert(String(character), replacing: .none) }
    }

    @discardableResult
    func send(_ names: String...) -> Bool { names.map { performAction($0, sender: nil) }.last ?? false }

    func pointer(_ kind: LoomEventKind, _ x: CGFloat, _ y: CGFloat, clicks: Int = 1, modifiers: LoomModifierFlags = []) {
        _ = press(InputEventStub(kind, at: CGPoint(x: x, y: y), clicks: clicks, modifiers: modifiers), at: CGPoint(x: x, y: y))
    }
}

extension NSRange {
    static let none = NSRange(location: NSNotFound, length: 0)

    init(_ location: Int, _ length: Int = 0) { self.init(location: location, length: length) }
}
