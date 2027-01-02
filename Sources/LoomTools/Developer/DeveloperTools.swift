import Foundation
@_spi(LoomTools) import LoomCore
@_spi(LoomTools) import LoomUI

extension LoomDeveloperSession {
    private func read() -> Element? {
        shown.removeAll(keepingCapacity: true)
        return view.automationElements { shown[$0] = $1 }
    }

    func element(_ id: String) -> Element? { read().flatMap { view.automationElement(id, in: $0) } }

    func projected(_ instances: [UInt64]) -> [Element] {
        _ = read()
        return instances.compactMap { shown[$0] }
    }

    func instance(of element: Element) -> UInt64? { shown.first { $0.value === element }?.key }

    func frame(of element: Element) -> CGRect { element.frame }

    func isVisible(_ element: Element) -> Bool { view.automationReach(element).isVisible }

    func hiddenReason(_ element: Element) -> String? { view.automationReach(element).hiddenReason(.automation) }

    func tapProblem(_ element: Element) -> String? { view.automationReach(element).tapProblem(.automation, responds: view.takesTap) }

    func tap(_ element: Element, at local: CGPoint?) -> Bool { view.automationTap(element, at: local) }

    func enter(_ text: String, into element: Element) -> Bool { view.automationType(text, into: element) }

    func scroll(_ element: Element, by distance: Double) {
        guard let id = instance(of: element) else { return }
        _ = runtime.request([.string("scrollFlight"), .int(Int(truncatingIfNeeded: id)), .double(distance), .bool(false)], observing: true)
        runtime.dirty = true
        view.needsLayout = true
    }

    func openMenu(of element: Element, at local: CGPoint?) -> Bool { view.automationMenu(element, at: local) }

    func focus(on element: Element) { view.focusField(id: element.style.id, selectAll: false) }

    func press(_ key: String) -> Bool { view.automationKey(key) }

    func select(_ index: Int, in element: Element) -> Bool { view.automationSelect(element, index: index) }
}
