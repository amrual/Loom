import Foundation
import LoomCore

public struct LoomHostedAccessibilityList {
    public let isEnabled: () -> Bool
    public let rows: () -> [Any]
    public let supplementaryViews: () -> [LoomPlatformView]

    public init(isEnabled: @escaping () -> Bool = { true }, rows: @escaping () -> [Any], supplementaryViews: @escaping () -> [LoomPlatformView] = { [] }) {
        (self.isEnabled, self.rows, self.supplementaryViews) = (isEnabled, rows, supplementaryViews)
    }
}

#if LOOM_PORTABLE
extension LoomView {
    private var eligibleHostedAccessibilityList: LoomHostedAccessibilityList? { !usesAppKitAccessibility && trust == .app ? hostedAccessibilityList : nil }

    var hostedListHidesAccessibilityParent: Bool { eligibleHostedAccessibilityList?.isEnabled() == false }

    var activeHostedAccessibilityList: LoomHostedAccessibilityList? {
        guard let list = eligibleHostedAccessibilityList, list.isEnabled() else { return nil }
        return list
    }

    @_spi(LoomDesktop) public func wantsAccessibilityRowProxy(_ element: Element) -> Bool {
        trust == .app && usesAccessibilityRowProxy?(element) == true
    }

    func isMountedAccessibilityRowProxy(_ element: Element) -> Bool {
        guard window != nil, !isHiddenOrHasHiddenAncestor, !element.style.hidden,
              element.style.accessibilityRole != "none", !rect(of: element).isEmpty else { return false }
        var node = element
        while let parent = node.parent {
            guard !parent.style.hidden, parent.style.accessibilityRole != "none",
                  parent.children.contains(where: { $0 === node }) else { return false }
            node = parent
        }
        return node === runtime.root
    }

    func isOffscreenAccessibilityRowProxy(_ element: Element) -> Bool {
        wantsAccessibilityRowProxy(element) && isMountedAccessibilityRowProxy(element)
            && visibleFrame(rect(of: element), of: element, inScrolls: true).isEmpty
    }

    @_spi(LoomDesktop) public func prepareAccessibilityRowAction(_ element: Element) -> Bool {
        guard wantsAccessibilityRowProxy(element) else { return true }
        guard isMountedAccessibilityRowProxy(element) else { return false }
        if isOffscreenAccessibilityRowProxy(element) {
            reveal(element, allScrollAncestors: true)
            return wantsAccessibilityRowProxy(element) && isMountedAccessibilityRowProxy(element)
        }
        return true
    }

    func reveal(_ e: Element, allScrollAncestors: Bool = false) {
        updateIfPending()
        guard let page = runtime.pageSession?.handle, let row = runtime.handles([e], observe: page.observe).first,
              var reply = page.observe([.string("revealSteps"), .int(row.index), .int(row.id)]) else { return }
        var moves: [Int: Double] = [:]
        while !reply.isAtEnd {
            guard let node = reply.count(), let distance = reply.double() else { return }
            moves[node] = distance
        }
        for ancestor in sequence(first: e, next: \.layoutParent).dropFirst() where ancestor.kind.isScroll {
            if allScrollAncestors, !isMountedAccessibilityRowProxy(e) { return }
            let isStrip = ancestor.kind == .hscroll
            if let distance = moves[Int(ancestor.node)], distance != 0 {
                if isStrip { scroll(ancestor, byX: distance) } else { scroll(ancestor, by: distance) }
            }
            if !isStrip, !allScrollAncestors { return }
        }
    }

    func visibleFrame(_ frame: CGRect, of e: Element, inScrolls: Bool) -> CGRect {
        var visible = frame.intersection(bounds)
        if inScrolls {
            var parent = e.layoutParent
            while let ancestor = parent {
                if ancestor.kind.isScroll { visible = visible.intersection(rect(of: ancestor)) }
                parent = ancestor.layoutParent
            }
        }
        return visible
    }
}
#endif
