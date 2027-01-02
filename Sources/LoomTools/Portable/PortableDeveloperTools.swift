#if LOOM_PORTABLE
import Foundation
import LoomCore
@_spi(LoomTools) import LoomUI

extension LoomDeveloperSession {
    private func controls() throws -> LoomSurfaceControls {
        guard let controls = view.surface.controls else { throw LoomToolError("this step needs a screen of LoomDesktop, and the view has none") }
        return controls
    }

    func element(_ id: String) -> Element? {
        let first = view.element(id: id)
        guard first?.frame.isEmpty == true else { return first }
        return view.elements(where: { $0.style.id == id && !$0.frame.isEmpty }, limit: 1).first ?? first
    }

    func projected(_ instances: [UInt64]) -> [Element] { instances.compactMap { runtime.projectedElement(instance: $0) } }

    func instance(of element: Element) -> UInt64? { runtime.projectedInstance(of: element) }

    func frame(of element: Element) -> CGRect {
        var paths: [ObjectIdentifier: [Value]] = [:]
        guard let path = runtime.pagePath(to: element, &paths), var reply = runtime.handle?.observe([.string("frame"), .list(path)]),
              let frame = reply.rect(), reply.isAtEnd else { return LoomFocusTraversal.absoluteFrame(element) }
        return frame
    }

    func isVisible(_ element: Element) -> Bool { view.automationVisible(element) }

    func hiddenReason(_ element: Element) -> String? { view.automationHiddenReason(element) }

    func tapProblem(_ element: Element) -> String? { view.automationTapProblem(element) }

    func tap(_ element: Element, at local: CGPoint?) -> Bool { view.automationTap(element, at: local) }

    func enter(_ text: String, into element: Element) -> Bool { view.automationType(text, into: element) }

    func scroll(_ element: Element, by distance: Double) {
        if element.kind == .hscroll { view.scroll(element, byX: distance) } else { view.scroll(element, by: distance) }
    }

    func openMenu(of element: Element, at local: CGPoint?) throws -> Bool { try controls().openMenu(of: element, at: local) }

    func focus(on element: Element) throws { try controls().focus(on: element) }

    func press(_ key: String) throws -> Bool { try controls().press(key) }

    func select(_ index: Int, in element: Element) throws -> Bool { try controls().select(index, in: element) }
}

extension LoomTheme {
    static func importThemes(from directory: URL) -> [(name: String, theme: LoomTheme)] { LoomThemeArtifact.themes(in: directory) }
}
#endif
