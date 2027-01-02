import LoomCore

enum FocusPlan {
    static let focusedFieldSlot = "$focusedField"

    static func publish(_ e: @autoclosure () -> Element?, after last: String, in runtime: LoomRustSession, keep: (String) -> Void) {
        guard runtime.document.slot(named: focusedFieldSlot) != nil, let id = published(e(), after: last) else { return }
        keep(id)
        runtime.set(focusedFieldSlot, .string(id))
    }

    static func published(_ e: Element?, after last: String) -> String? {
        let id = e.flatMap(LoomFocusTraversal.fieldId) ?? ""
        return id == last ? nil : id
    }
}
