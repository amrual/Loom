import AppKit
import LoomApp
import LoomBridge
import LoomCore

extension LoomPageView {
    func value(of slot: String) -> LoomApp.Value? { rowSession?.value(of: slot) }
    func projectedPoint(fromView point: CGPoint) -> CGPoint { point }
    @discardableResult func handle(_ name: String, _ arguments: [LoomApp.Value] = []) -> Bool {
        defer { updateNow() }
        return rowSession?.handle(name, arguments) == true
    }
    func exposeSubviewsToAccessibility() {
        (self as? LoomMacPageView)?.hostAccessibilityChildren = { [weak self] _ in NSAccessibility.unignoredChildren(from: self?.subviews ?? []) }
    }
    func orderPageAccessibility(of screen: LoomScreenHost) {
        (self as? LoomMacPageView)?.hostAccessibilityChildren = { [weak screen, weak self] _ in
            guard let screen, let content = self else { return nil }
            let bar = screen.navigationBarSurface
            let children = NSAccessibility.unignoredChildren(from: content.subviews.filter { $0 !== bar })
            guard let bar, bar.superview === content else { return children }
            let header = NSAccessibility.unignoredChildren(from: [bar])
            guard !bar.isHidden, let window = bar.window, !header.isEmpty else { return header + children }
            return LoomPlatformView.readingOrder(children, (header, window.convertToScreen(bar.convert(bar.bounds, to: nil))))
        }
    }
}
