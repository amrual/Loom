import Foundation
import LoomApp; import LoomCore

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
    func splitTrailingHost(reservedWidth: CGFloat?) -> LoomChromePage?
}

public extension LoomPageView {
    var splitPaneView: LoomPlatformView { self }
    var view: LoomPlatformView { self }
    var mountHost: LoomHost { self }
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

public final class LoomSplitSlot: LoomHostFramedControl {
    public let view: LoomPlatformView

    public var mountHost: LoomHost { view }

    public init(_ view: LoomPlatformView) {
        self.view = view
    }

    public func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}
