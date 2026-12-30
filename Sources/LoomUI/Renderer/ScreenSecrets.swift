import CLoomHost
import LoomCore

extension Screen {
    public func setSecretText(_ text: String?, for name: String) {
        guard !name.isEmpty, type.setSecret(text, for: name) else { return }
        holdsOldSecrets = true
        for known in type.secretTexts.values where known.name == name {
            known.element?.textLayout = nil
            (known.element?.renderObject as? Look)?.forgetText()
        }
        runtime.root.invalidateSubtreeLayout()
        requestHostFrame(260)
    }

    func forgetOldSecrets(placed: Bool = false) {
        guard holdsOldSecrets else { return }
        var drawn = false
        for known in type.secretTexts.values {
            guard let look = known.element?.renderObject as? Look else { continue }
            if look.forgetUndrawnText(generation: type.looks, turn: painter.turn) { drawn = true }
        }
        if placed && !drawn && !runtime.hasPendingChanges { holdsOldSecrets = false }
    }
}
