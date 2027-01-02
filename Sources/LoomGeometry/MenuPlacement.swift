import CLoomBridge
import Foundation


extension LoomControlRect {
    package init(_ r: CGRect?) { self.init(x: Double(r?.minX ?? 0), y: Double(r?.minY ?? 0), width: Double(r?.width ?? .nan), height: Double(r?.height ?? 0)) }
}

package enum LoomMenuPlacement {
    package static let inset: CGFloat = 20, shadowInset: CGFloat = 40
    package static let topPanelOverlap: CGFloat = 40, topPanelDrop: CGFloat = 25

    package static func surfaceSize(content: CGSize) -> CGSize { CGSize(width: content.width + 2 * inset, height: content.height + 2 * inset) }
    package static func panelFrame(in surface: CGSize) -> CGRect {
        CGRect(x: inset, y: inset, width: max(0, surface.width - 2 * inset), height: max(0, surface.height - 2 * inset))
    }
}

extension LoomMenuPanelLayout {
    package init(bounds: CGRect, body: CGRect?, collapsed: CGRect?, radius: CGFloat, glass: Bool, hosts: Bool, dark: Bool) {
        self = loom_menu_layout(.init(bounds), .init(body), .init(collapsed), radius, glass, hosts, dark)
    }

    package var limit: CGRect? { hits.width.isNaN ? nil : CGRect(x: hits.x, y: hits.y, width: hits.width, height: hits.height) }
}

package typealias LoomMenuPlace = CLoomBridge.LoomMenuPlace

extension LoomMenuPlace {
    package init(_ content: CGSize = .zero, shown: CGRect? = nil, row: CGRect? = nil, button: CGRect? = nil, source: CGRect? = nil,
                 parent: CGRect? = nil, owner: CGRect? = nil, screen: CGRect? = nil) {
        self.init()
        (self.shown, self.row, self.button, self.source) = (.init(shown), .init(row), .init(button), .init(source))
        (self.parent, self.owner, self.screen) = (.init(parent), .init(owner), .init(screen))
        (width, height) = (content.width, content.height)
    }

    package var placed: LoomMenuPlaced { loom_menu_place(self, .nan, 0, 0, 0, false, nil, 0) }
}
