import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

protocol TextEditorHistory: AnyObject {
    var editor: LoomTextEditor? { get set }
    var canUndo: Bool { get }
    var canRedo: Bool { get }
    var groupingLevel: Int { get }
    func beginUndoGrouping()
    func endUndoGrouping()
    func undo()
    func redo()
    func record(_ range: NSRange, replacing removed: NSRange, in source: NSAttributedString, selection: NSRange)
    func removeAllActions()
    func removeActions(of editor: LoomTextEditor)
}

final class TextEditorUndoStack: TextEditorHistory {
    static let limit = 100
    private enum Action { case run(() -> Void), edit(NSRange, NSAttributedString, NSRange) }
    private lazy var stack = try? LoomBridgeObject(loom_editor_open(0, [1, UInt8(Self.limit)], 2))
    private var actions: [UInt64: Action] = [:]
    private var state = LoomEditorHistory()
    weak var editor: LoomTextEditor?

    var groupingLevel: Int { state.level }
    var isApplying: Bool { state.applying }
    var canUndo: Bool { editor?.allowsHistoryChanges?() != false && (editor?.hasOpenGroup == true || state.undo) }
    var canRedo: Bool { editor?.allowsHistoryChanges?() != false && state.redo }

    func beginUndoGrouping() { advance(.begin) }
    func endUndoGrouping() { advance(.end) }
    func removeAllActions() { advance(.clear) }
    func removeActions(of editor: LoomTextEditor) { advance(.remove, owner: editor) }
    func undo() { apply(.undo) }
    func redo() { apply(.redo) }

    func register(for editor: LoomTextEditor, _ action: @escaping (LoomTextEditor) -> Void) {
        register(owner: editor) { [weak editor, identity = editor.historyIdentity] in if let editor, editor.historyIdentity === identity { action(editor) } }
    }

    func register(owner: LoomTextEditor? = nil, _ action: @escaping () -> Void) {
        if let owner, owner.history !== self { owner.sharedHistories.insert(self) }
        advance(.record, owner: owner, action: .run(action))
    }

    func record(_ range: NSRange, replacing removed: NSRange, in source: NSAttributedString, selection: NSRange) {
        guard let editor else { return }
        let text = removed.length == 0 ? NSAttributedString(string: "") : source.attributedSubstring(from: removed)
        advance(.record, owner: editor, action: .edit(range, text, selection))
    }

    private func advance(_ request: LoomEditorRequest, owner: LoomTextEditor? = nil, action: Action? = nil) {
        guard let stack else { return }
        var query = LoomEditorQuery()
        query.request = request
        if let owner { query.owner = UInt64(UInt(bitPattern: ObjectIdentifier(owner.historyIdentity))) }
        let result = loom_editor_target(stack.id, "", 0, .init(), false, 0, false, false, -1, 0, query)
        state = result.history
        if let action, state.action != 0 { actions[state.action] = action }
        if state.released != 0 { actions[state.released] = nil }
        if result.retired.id != 0, let bytes = try? result.retired.bytes() {
            var reader = LoomRustReader(bytes)
            while let id = reader.integer(8) { actions[id] = nil }
        }
    }

    private func apply(_ request: LoomEditorRequest) {
        guard editor?.allowsHistoryChanges?() != false, !isApplying else { return }
        editor?.breakUndoCoalescing()
        advance(request)
        while let action = actions.removeValue(forKey: state.action) {
            switch action {
            case let .run(perform): perform()
            case let .edit(range, text, selection): editor?.applyHistory(range: range, text: text, selection: selection)
            }
            advance(.next)
        }
        editor?.onHistoryApplied?()
    }
}
