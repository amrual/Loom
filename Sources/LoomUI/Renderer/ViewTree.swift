import Foundation
import LoomCore
import LoomGeometry
import LoomNavigation
@_spi(LoomDesktop) import LoomUI

struct ViewTree {
    private(set) var look: [Int] = []

    init(_ root: LoomHostView) { add(root) }

    private mutating func add(_ object: AnyObject, _ frame: CGRect, _ opacity: Double, _ scale: CGSize, _ fill: LoomColor?, _ rest: [Double]) {
        var hasher = Hasher()
        hasher.combine(ObjectIdentifier(object))
        hasher.combine(Self.numbers(frame))
        hasher.combine([Double(scale.width), Double(scale.height), opacity])
        hasher.combine(rest)
        if let ink = Ink(fill ?? .clear) { hasher.combine(ink.packed) }
        look.append(hasher.finalize())
    }

    private static func numbers(_ rect: CGRect?) -> [Double] { rect.map { [Double($0.minX), Double($0.minY), Double($0.width), Double($0.height)] } ?? [] }

    private mutating func add(_ view: LoomHostView) {
        guard !view.isHidden, view.shownOpacity > 0 else { return }
        let document = view as? LoomView
        if document == nil { view.layoutIfNeeded() } else { document?.updateIfPending() }
        let picture = view.paintedPicture, clips = view.shownClips, mask = view.shownMask
        var rest = [Double(view.shownCornerRadius), view.masksToBounds ? 1 : 0, view.contentsFade?.start ?? 0, Double(view.frameCenterRotation), Double(clips.rounded.count), Double(mask?.radius ?? 0)]
        rest += Self.numbers(picture?.frame) + Self.numbers(clips.viewport) + Self.numbers(mask?.frame) + Self.numbers(view.shownContent)
        if let blink = view.blink { rest += [blink.lowerBound, blink.upperBound] }
        add(view, view.shownFrame, view.shownOpacity, view.shownScale, view.shownColor, rest)
        if let element = (view as? LoomPresentationHost)?.presented?.element { look.append(ObjectIdentifier(element).hashValue) }
        if let picture { look.append(ObjectIdentifier(picture.image).hashValue) }
        if let page = document?.surface as? Screen, let handle = page.hostedPage?.handle, handle != page.toldPage { look.append(handle.hashValue) }
        defer { look.append(0) }
        if view is LoomNativeContainerView { return view.paintedSubviews.forEach { add($0) } }
        let parts = view.paintedParts
        parts.under.forEach { add($0) }
        document?.contextPaintLayers(visible: view.bounds).forEach { add($0) }
        if let hosted = (view as? LoomLayerView)?.hosted { add(hosted) }
        for part in parts.over {
            switch part {
            case let .view(child): add(child)
            case let .layer(layer): add(layer)
            }
        }
    }

    private mutating func add(_ layer: SimpleLayer) {
        guard !layer.isHidden, layer.shownOpacity > 0 else { return }
        let picture = layer.paintedPicture, mask = layer.shownMask
        var rest = [Double(layer.cornerRadius), Double(layer.zPosition), layer.masksToBounds ? 1 : 0, layer.contentsFade?.start ?? 0, Double(layer.shownTurn), Double(mask?.radius ?? 0)]
        rest += Self.numbers(mask?.frame) + Self.numbers(layer.shownContent)
        if let dust = layer as? LoomDustLayer {
            rest.append(dust.isFrozen ? 1 : 0)
            for word in dust.words {
                rest += [Double(word.rect.minX), Double(word.rect.minY), Double(word.rect.width), Double(word.rect.height)]
                rest += [Double(word.births), Double(word.seed), Double(word.from), Double(word.until)]
            }
        }
        add(layer, layer.shownFrame, layer.shownOpacity, layer.shownScale, layer.paintedFill, rest)
        if let image = picture?.image, layer.updatePicture == nil { look.append(ObjectIdentifier(image).hashValue) }
        defer { look.append(0) }
        if let host = (layer as? LoomLayerHostRootLayer)?.host { add(host.view) }
        layer.sublayers?.forEach { add($0) }
    }
}
