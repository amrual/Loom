#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomTools
import LoomUI
import XCTest

final class CodeEditorChangeTests: XCTestCase {
    private struct Dice: RandomNumberGenerator {
        var state: UInt64

        mutating func next() -> UInt64 {
            state &+= 0x9E37_79B9_7F4A_7C15
            var z = state
            z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
            z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
            return z ^ (z >> 31)
        }
    }

    private static let loom = """
    import ui
    state total = 1
    state name = "a"

    component Card(title, note) {
        VStack(spacing: 5%) {
            Text("\\(title) of \\(total + 1)").color("#FF8800").padding(4.5)
            ui.card(total, $name).padding(true) // total and name
            /* note
               over lines */
            Text("漢字 \\"quoted\\" 👩‍👩‍👧 e\u{301}").font(.body)
        }
    }
    let שלום = [total, 1_000, .left]

    """
    private static let loomParts = ["a", "total", "name", " ", "\t", "\"", "\"\"\"", "/*", "*/", "//", "\\", "\\(", "(", ")", "{", "}", ".", "$", "5%", "#", "\n", "\r\n", "\r", "state ", "state\n", "state a", "ui.", ";",
                                    "漢", "👩‍👩‍👧", "\u{301}", "e\u{301}", "שלום", "السلام", "1.5", "\u{2028}", "\n\nstate total\n\n", "Text(\"x\")\nstate b = 2\n// c\n"]

    private var hasFailed: Bool { testRun?.totalFailureCount ?? 0 > 0 }

    func testAnEditedEditorShowsWhatAFreshOneShows() {
        let windows = (0..<2).map { _ in LoomViewWindow(size: CGSize(width: 420, height: 300)) }
        let editors = windows.map { window -> LoomCodeEditorView in
            let editor = LoomCodeEditorView(frame: CGRect(x: 0, y: 0, width: 420, height: 300))
            window.root.addSubview(editor)
            return editor
        }
        func selection(_ editor: LoomCodeEditorView) -> Range<Int> {
            let ends = editor.view.runtime.value(of: "selection")?.asList?.compactMap(\.asInt) ?? []
            return (ends.min() ?? 0)..<(ends.max() ?? 0)
        }
        let edited = editors[0], fresh = editors[1], names = ["rows", "numbers", "fills", "boxes", "swatches", "contentHeight", "text", "selection", "caret"]
        for editor in editors { editor.edit(["kind": "focus", "focused": true]) }
        edited.setText(String(repeating: Self.loom, count: 5), language: .loom)
        var dice = Dice(state: 3)
        for step in 0..<120 {
            let count = edited.text.count, at = Int.random(in: 0...count, using: &dice)
            edited.edit(["kind": "select", "start": .int(at), "end": .int(min(count, at + (Int.random(in: 0..<3, using: &dice) == 0 ? Int.random(in: 0..<60, using: &dice) : 0)))])
            switch Int.random(in: 0..<8, using: &dice) {
            case 0: edited.view.handle("fieldKey", ["return", "code", .bool(false), []])
            case 1: edited.edit(["kind": "command", "name": "deleteBackward", "shift": false])
            case 2: edited.edit(["kind": "paste", "text": .string(Self.loomParts.randomElement(using: &dice)! + "\n" + Self.loomParts.randomElement(using: &dice)!)])
            default: for _ in 0..<2 { edited.edit(["kind": "insert", "text": .string(Self.loomParts.randomElement(using: &dice)!)]) }
            }
            fresh.setText("", language: .plain)
            fresh.setText(edited.text, language: .loom)
            let selected = selection(edited)
            fresh.edit(["kind": "select", "start": .int(selected.lowerBound), "end": .int(selected.upperBound)])
            for editor in editors {
                editor.view.scroll(id: "scroll", toOffset: 0, animated: false)
                editor.view.updateNow()
                editor.edit(["kind": "focus", "focused": true])
            }
            XCTAssertEqual(selection(fresh), selected)
            for name in names { XCTAssertEqual(edited.view.runtime.value(of: name), fresh.view.runtime.value(of: name), "\(name), step \(step)") }
            if hasFailed { return }
        }
    }
}
#endif
