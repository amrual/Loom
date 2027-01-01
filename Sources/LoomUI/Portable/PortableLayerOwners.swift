#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public extension LoomHostLayer {
    var owningHost: LoomHost? { (self as? SimpleLayer)?.owner }
}

public extension LoomView {
    func layer(of element: Element) -> SimpleLayer? {
        (mountedLayer(element) ?? pageSlot(element).flatMap(mountedLayer)).flatMap { $0.isCurrent ? $0.view.hosted : nil } ?? nativeView(for: element)?.layer
    }
}

public extension SimpleLayer {
    func convert(_ rect: CGRect, to layer: SimpleLayer?) -> CGRect {
        let y = hasFlippedSublayers == (layer?.hasFlippedSublayers ?? false) ? rect.minY : rect.maxY
        return CGRect(origin: convert(CGPoint(x: rect.minX, y: y), to: layer), size: rect.standardized.size)
    }

    func convert(_ rect: CGRect, from layer: SimpleLayer?) -> CGRect {
        if let layer { return layer.convert(rect, to: self) }
        let point = CGPoint(x: rect.minX, y: hasFlippedSublayers ? rect.maxY : rect.minY)
        return CGRect(origin: convert(point, from: nil), size: rect.standardized.size)
    }
}

extension CGPoint {
    func moved(by offset: CGPoint) -> CGPoint { CGPoint(x: x + offset.x, y: y + offset.y) }
}

extension SimpleLayer {
    fileprivate var owner: LoomHostView? {
        guard let keeper else { return superlayer?.owner }
        guard hostedMount != nil, let view = keeper.superview else { return hostedMount == nil ? keeper : nil }
        guard let document = (view as? LoomView)?.documentLayer else { return view }
        return document.owner
    }

    func gap(to layer: SimpleLayer) -> CGPoint {
        guard let own = ground, let other = layer.ground else { return .zero }
        return CGPoint(x: own.x - other.x, y: own.y - other.y)
    }

    private var ground: CGPoint? {
        guard let keeper else { return superlayer?.ground }
        let start = (self is LoomViewLayer ? keeper.superview : keeper)?.convert(CGPoint.zero, to: nil) ?? .zero
        let outermost = sequence(first: keeper) { $0.superview }.reduce(keeper) { $1 }
        guard let document = (outermost as? LoomView)?.documentLayer else { return start }
        return start.moved(by: document.origin).moved(by: document.ground ?? .zero)
    }
}
#endif
