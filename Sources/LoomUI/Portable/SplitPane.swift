import Foundation
import LoomApp; import LoomCore

public enum LoomSplitSidebarSide: String {
    case leading
    case trailing
}

public struct LoomSplitProportion: Equatable {
    public var min: CGFloat
    public var max: CGFloat

    public init(min: CGFloat, max: CGFloat) {
        self.min = min
        self.max = max
    }
}

public protocol LoomSplitPane: AnyObject {
    var splitPaneView: LoomPlatformView { get }
    var splitPaneIsLoaded: Bool { get }
    var splitPaneInsets: NSEdgeInsets { get }
    func splitPanePrepare(frame: CGRect)
    func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat, relayout: Bool)
    func splitPaneWillAppear(_ animated: Bool)
    func splitPaneDidAppear(_ animated: Bool)
    func splitPaneWillDisappear(_ animated: Bool)
    func splitPaneDidDisappear(_ animated: Bool)
    func splitPaneSetOverlayMode(_ overlay: Bool)
    func splitPaneDismissOverlay()
}

public extension LoomSplitPane {
    var splitPaneIsLoaded: Bool { true }
    var splitPaneInsets: NSEdgeInsets { NSEdgeInsets() }
    func splitPanePrepare(frame: CGRect) {}
    func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat, relayout: Bool) {}
    func splitPaneWillAppear(_ animated: Bool) {}
    func splitPaneDidAppear(_ animated: Bool) {}
    func splitPaneWillDisappear(_ animated: Bool) {}
    func splitPaneDidDisappear(_ animated: Bool) {}
    func splitPaneSetOverlayMode(_ overlay: Bool) {}
    func splitPaneDismissOverlay() {}
}

public protocol LoomSplitTrailingOwner: AnyObject {
    var splitOwnerIsCovered: Bool { get }
    var splitOwnerNavigationMinY: CGFloat { get }
    func splitTrailingHost(reservedWidth: CGFloat?) -> LoomView?
}

public extension LoomPageView {
    var splitPaneView: LoomPlatformView { self }
    var view: LoomPlatformView { self }
    var mountHost: LoomHost { self }
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
}

public final class LoomSplitSlot: LoomHostFramedControl {
    public let view: LoomPlatformView

    public var mountHost: LoomHost { view }

    public init(_ view: LoomPlatformView) {
        self.view = view
    }

    public func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
}

public protocol LoomSplitDelegate: AnyObject {
    func splitViewDidNeedSwapToLayout(state: LoomSplitState)
    func splitViewIsCanMinimisize() -> Bool
    func splitViewShouldResize(at point: CGPoint)
    func splitResizeCursor(at point: CGPoint) -> LoomSplitCursor?
}

public extension LoomSplitDelegate {
    func splitViewIsCanMinimisize() -> Bool { false }
    func splitViewShouldResize(at point: CGPoint) {}
    func splitResizeCursor(at point: CGPoint) -> LoomSplitCursor? { nil }
}
