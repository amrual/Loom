public enum LoomMaterialKind: String, CaseIterable, Equatable, Sendable {
    case window
    case hudWindow
    case titlebar
    case popover
    case light
    case dark
    case ultraDark
    case menu
    case selection

    public var isFull: Bool {
        switch self {
        case .light, .dark, .ultraDark, .menu, .selection: return true
        case .window, .hudWindow, .titlebar, .popover: return false
        }
    }
}
