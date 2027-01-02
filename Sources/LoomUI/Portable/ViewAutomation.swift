import Foundation
import LoomCore

#if LOOM_PORTABLE
extension LoomView {
    @_spi(LoomTools) public func tap(_ element: Element, at local: CGPoint? = nil) {
        runtime.withoutDirectInput { activate(element, at: local) }
    }

    @_spi(LoomTools) public func findTappable(_ query: String) -> Element? {
        AutomationInspectionPolicy.findTappable(in: runtime.root, query: query, isInteractive: isInteractive)
    }

    @_spi(LoomTools) public func inspectionRows() -> [[String: Any]] { inspection(nil) }

    private func inspection(_ query: ElementInspectionQuery?) -> [[String: Any]] {
        let host = LoomViewInspection(self)
        return query.map(host.inspectionTree) ?? host.inspectionOfEverything()
    }

    @_spi(LoomTools) public func agentTree(limit: Int, details: Bool = false, element: String? = nil, question: String? = nil, tokens: Int = 8000, analysis: Bool = false) -> [[String: Any]] {
        inspection(ElementInspectionQuery(limit: limit, details: details, element: element, question: question, tokens: tokens, analysis: analysis))
    }

    private func reach(_ element: Element) -> LoomElementReach {
        LoomElementReach(element, in: bounds) { $0.frame.isEmpty ? self.rect(of: $0) : self.drawnFrameInRoot($0) }
    }

    @_spi(LoomTools) public func automationVisible(_ element: Element) -> Bool { reach(element).isVisible }

    @_spi(LoomTools) public func automationHiddenReason(_ element: Element) -> String? {
        reach(element).hiddenReason(.automation)
    }

    @_spi(LoomTools) public func automationTapProblem(_ element: Element) -> String? {
        reach(element).tapProblem(.automation, responds: isInteractive)
    }

    @_spi(LoomTools) public func automationTap(_ element: Element, at local: CGPoint? = nil) -> Bool {
        guard automationVisible(element) else { return false }
        if element.style.disabled && element.kind == .button { return true }
        guard isInteractive(element) else { return element.style.disabled }
        tap(element, at: local)
        return true
    }

    @_spi(LoomTools) public func automationType(_ input: String, into element: Element) -> Bool {
        runtime.withoutDirectInput {
            if !element.style.secretField.isEmpty { return automationTypeSecret(input, into: element) }
            guard AutomationActionPolicy.canType(visible: automationVisible(element), disabled: element.style.disabled,
                                                 isTextField: element.kind == .textField || element.kind == .searchField,
                                                 hasBindingOrChange: element.style.binding != nil || element.style.onChange != nil) else { return false }
            return runtime.write(.string(element.style.text + input), to: element)
        }
    }

    func activate(_ e: Element, directInput: Bool = false, action: Int32? = nil, at local: CGPoint? = nil) {
        guard LoomPointerPress.canActivate(e, isBusy: runtime.hasBusy && e.isInBusySubtree) else { return }
        activeElement = e
        guard runtime.writeToggle(e, to: e.style.value == 0, allowsChange: action == nil, directInput: directInput) else { return }
        if let a = action ?? e.style.onTap { runtime.perform(action: a, on: e, arguments: action == nil ? tapPointArguments(e, local) : [], directInput: directInput) }
    }
}
#endif

@_spi(LoomTools) public extension LoomPageView {
    func findTappable(_ query: String) -> Element? {
        #if os(macOS) && !LOOM_PORTABLE
        guard let root = automationElements else { return nil }
        return withExtendedLifetime(root) {
            guard let found = AutomationInspectionPolicy.findTappable(in: root, query: query, isInteractive: takesTap) else { return nil }
            for child in sequence(first: found, next: \.parent) {
                guard let parent = child.parent else { break }
                parent.children = []
                (child.renderObject as? LoomRowReference)?.parent = parent
            }
            return found
        }
        #else
        return (self as? LoomView)?.findTappable(query)
        #endif
    }

    func tap(_ element: Element, at local: CGPoint? = nil) {
        #if os(macOS) && !LOOM_PORTABLE
        _ = automationTap(element, at: local)
        #else
        (self as? LoomView)?.tap(element, at: local)
        #endif
    }

    func layoutFindings(safeArea: CGRect? = nil) -> [[String: Any]] {
        LoomElementIndex(inspectionRows()).validate(safeArea: safeArea ?? bounds, dark: theme.isDark)
    }

    func automationVisible(_ element: Element) -> Bool {
        #if os(macOS) && !LOOM_PORTABLE
        return automationReach(element).isVisible
        #else
        return (self as? LoomView)?.automationVisible(element) == true
        #endif
    }

    #if LOOM_PORTABLE
    func inspectionRows() -> [[String: Any]] { (self as? LoomView)?.inspectionRows() ?? [] }
    func agentTree(limit: Int, details: Bool = false, element: String? = nil, question: String? = nil, tokens: Int = 8000) -> [[String: Any]] {
        (self as? LoomView)?.agentTree(limit: limit, details: details, element: element, question: question, tokens: tokens) ?? []
    }
    func automationTap(_ element: Element, at local: CGPoint? = nil) -> Bool {
        (self as? LoomView)?.automationTap(element, at: local) == true
    }
    func automationType(_ input: String, into element: Element) -> Bool {
        (self as? LoomView)?.automationType(input, into: element) == true
    }
    #endif
}
