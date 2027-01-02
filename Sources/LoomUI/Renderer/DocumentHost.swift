import LoomCore
@_spi(LoomDesktop) import LoomUI

final class DesktopSecretInput: LoomSecretHolder {
    let field: LoomSecretField
    private weak var screen: Screen?
    private weak var element: Element?
    private let name: String
    private var codeLimit: Int?

    init(screen: Screen, name: String, field: LoomSecretField) {
        self.screen = screen
        self.field = field
        self.name = name
    }

    private var mounted: Element? {
        element.flatMap { $0.style.secretField == name && screen?.fieldIsVisible($0) == true ? $0 : nil }
    }

    var secretText: String { (screen?.top.isLed == true ? screen?.hostedPage?.secretText(name) : screen?.painter.texts[.secret(name)]) ?? "" }
    func setSecretText(_ text: String) { if mounted != nil { screen?.setText(.secret(name), text) } }
    func submitSecretText() { if let e = mounted { screen?.submit(e, secretText) } }

    func refresh(canAttach: Bool) {
        guard let screen else { return }
        let previous = mounted
        if field.isAttached, previous == nil {
            field.detach(self)
            (element, codeLimit) = (nil, nil)
            screen.setText(.secret(name), "")
        }
        guard let current = previous ?? (canAttach ? screen.input(name, secretOnly: true) : nil) else { return }
        element = current
        let limit = current.kind == .codeField ? Field.limit(current) : nil
        let typed = secretText, text = previous == nil && typed.isEmpty ? screen.painter.texts[.secret(name)] : typed
        if limit != codeLimit || previous == nil && !text.isEmpty {
            codeLimit = limit
            screen.setText(.secret(name), text)
        }
        guard canAttach, !field.isAttached else { return }
        field.attach(self) { [weak self] in
            guard let e = self?.mounted, !e.style.disabled else { return false }
            return self?.screen?.focus(e, selectAll: false) == true
        }
    }
}
