import Foundation
import LoomApp
import LoomCore
import LoomGeometry

struct LoomBackingTarget {
    private let layers: [LoomPlatformLayer]
    private let pageCount: Int
    private let key = "loom.elementBacking." + UUID().uuidString

    init(_ element: Element, in view: any LoomPageView, withHosted: Bool) {
        let shown = (view as? LoomMacPageView)?.layers(of: element)
        let drawn = shown?.drawn ?? []
        pageCount = drawn.count
        layers = withHosted ? drawn + (shown?.natives ?? []) : drawn
    }

    func isAttached(_ element: Element, in view: any LoomPageView) -> Bool {
        guard pageCount > 0, let shown = (view as? LoomMacPageView)?.layers(of: element)?.drawn else { return false }
        return layers.prefix(pageCount).elementsEqual(shown, by: ===)
    }

    var contentsScale: CGFloat { layers.first?.contentsScale ?? 1 }

    func frame(of element: Element, in view: any LoomPageView) -> CGRect {
        view.rowRect(of: element)
    }

    func picture(of element: Element, in view: any LoomPageView, frame: CGRect, scale: CGFloat) -> LoomPixelImage? {
        guard let root = view.layer, isAttached(element, in: view) else { return nil }
        return LoomLayerSnapshot.image(of: layers, in: frame, relativeTo: root, scale: scale)
    }

    func displayed(in frame: CGRect, element: Element?, view: any LoomPageView) -> (frame: CGRect, image: LoomPixelImage)? {
        guard let window = view.window, let root = view.layer,
              let reference = layers.first(where: { LoomLayerSnapshot.opacity(of: $0, relativeTo: root) > 0 }) else { return nil }
        let model = reference.convert(reference.bounds, to: root), shown = LoomLayerSnapshot.frame(of: reference, relativeTo: root)
        let area = LoomElementPicturePlan.displayedArea(frame, model: model, shown: shown, visible: view.bounds.intersection(view.visibleRect))
        return LoomLayerSnapshot.image(of: layers, in: area, relativeTo: root, scale: window.backingScaleFactor).map { (area, $0) }
    }

    func conceal(_ hidden: Bool, element: Element?, in view: (any LoomPageView)?, for seconds: TimeInterval?) {
        if hidden { LoomLayerConceal.hide(layers, key: key, safety: seconds) }
        else { LoomLayerConceal.show(layers, key: key) }
    }
}
