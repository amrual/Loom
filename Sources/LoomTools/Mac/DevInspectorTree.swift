#if DEBUG
import AppKit
import LoomCore
@_spi(LoomTools) import LoomUI

extension DevInspectorTree {
    public static func windowRect(_ rect: CGRect, in view: NSView) -> CGRect {
        let converted = view.convert(rect, to: nil)
        let height = view.window?.contentView?.bounds.height ?? converted.maxY
        return CGRect(x: converted.minX, y: height - converted.maxY, width: converted.width, height: converted.height)
    }

    public static func loom(_ view: any LoomPageView, screen: String?, depth: Int, limit: Int, element: String? = nil, question: String? = nil, tokens: Int = 8000) -> [String: Any] {
        let items = view.agentTree(limit: limit, details: true, element: element, question: question, tokens: tokens)
        return tree(title: view.pageDocument?.title ?? "", bounds: view.bounds, screen: screen, depth: depth, items: items, convert: { windowRect($0, in: view) }) { _ in nil }
    }

    public static func element(_ id: String, in view: any LoomPageView) -> CGRect? {
        view.pageRect(id: id, skipHidden: true)
    }

    public static func loomViews(in root: NSView) -> [any LoomPageView] {
        var out: [any LoomPageView] = []
        func visit(_ view: NSView) {
            if view.isHidden { return }
            if let loom = view as? any LoomPageView {
                out.append(loom)
            }
            view.subviews.forEach(visit)
        }
        visit(root)
        return out
    }

    public static func legacy(_ root: NSView, depth: Int, limit: Int) -> [[String: Any]] {
        var out: [[String: Any]] = []
        func visit(_ view: NSView, _ level: Int) {
            guard out.count < limit, level <= depth, !view.isHidden, view.alphaValue > 0 else { return }
            let text = view is NSSecureTextField ? nil : (view as? NSTextField)?.stringValue
            let loom = view is any LoomPageView
            out.append(legacyItem(name: NSStringFromClass(type(of: view)), depth: level, frame: windowRect(view.bounds, in: view), identifier: view.accessibilityIdentifier(), text: text, loom: loom))
            if loom { return }
            for child in view.subviews { visit(child, level + 1) }
        }
        visit(root, 0)
        return out
    }

    public static func view(axid: String, in root: NSView) -> NSView? {
        if root.accessibilityIdentifier() == axid { return root }
        for child in root.subviews where !child.isHidden {
            if let found = view(axid: axid, in: child) { return found }
        }
        return nil
    }
}
#endif
