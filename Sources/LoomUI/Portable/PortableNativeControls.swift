#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

extension LoomView {
    var nativeKinds: Set<NodeKind> { context.makeNativeControl == nil ? [] : context.nativeControls.union([.searchField, .tokenField]) }

    func flushingNativeChange(_ body: () -> Void) { body(); updateIfPending() }

    func attach(_ input: LoomNativeTextInput, to element: Element) {
        input.onSubmit = { [weak self, weak element] text in
            guard let self, let element else { return }
            LoomNativeControlChange.submit(text, of: element, in: self.runtime, field: nil)
        }
    }

    var focusedControl: Element? {
        guard let target = window?.focusTarget, let slots else { return nil }
        let view = (target as? LoomViewInput)?.view ?? target as? LoomHostView
        return mountedControls.first { element in
            slots.focusTarget(of: element) === target || slots.host(of: element)?.hostView.map { view?.isDescendant(of: $0) == true } == true
        }
    }

    func observeControlFocus() {
        controlFocus.map(NotificationCenter.default.removeObserver)
        controlFocus = nil
        guard let window, !nativeKinds.isEmpty, runtime.document.slot(named: FocusPlan.focusedFieldSlot) != nil else { return }
        controlFocus = NotificationCenter.default.observe(LoomViewWindow.didChangeFocusNotification, of: window) { [weak self] in self?.publishFocusedField() }
        publishFocusedField()
    }

    var focusedInputElement: Element? { focusedInput }

    func inputTarget(of element: Element) -> LoomFocusTarget { slots?.focusTarget(of: pageSlot(element) ?? element) ?? focusTarget(of: element) }

    public func hostsControl(_ element: Element) -> Bool { element.kind != .media && nativeView(for: element) != nil }

    package func hostsControl(_ identity: UInt64) -> Bool { pageSlots.mounts[identity].map { hostsControl($0.element) } == true }

    @discardableResult public func focusHostedControl(_ input: Element) -> Bool {
        guard let window, let target = slots?.focusTarget(of: pageSlot(input) ?? input), input.kind != .media else { return false }
        return window.makeFirstResponder(target)
    }
}
#endif
