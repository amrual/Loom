import Foundation
import LoomCore

public extension Element {
    var isMounted: Bool { (renderObject as? LoomHostLayer)?.appKitLayer?.superlayer != nil }
}

open class LoomHostedArtwork: LoomInlineMedia, LoomLayerProvider {
    public let nativeContent: LoomHostLayer
    public let playsMedia: Bool
    public let playbackVisibleAncestorID: String?
    public private(set) weak var attachedHost: LoomHost?
    public var host: LoomPlatformView? { attachedHost as? LoomPlatformView }
    public private(set) var isPlayable = false
    public private(set) var colorSpace = LoomRasterSpace.sRGB

    public init(_ layer: LoomHostLayer = SimpleLayer(), playsMedia: Bool = true, visibleAncestor: String? = nil) {
        (nativeContent, self.playsMedia, playbackVisibleAncestorID) = (layer, playsMedia, visibleAncestor)
    }

    open func arrange(_ element: LoomMediaSlot, size: CGSize, scale: CGFloat, theme: LoomTheme) {}
    open func hostChanged() {}
    open func playbackChanged() {}

    public func update(_ element: LoomMediaSlot, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {
        colorSpace = space
        arrange(element, size: size, scale: scale, theme: theme)
    }

    public func attached(to host: LoomHost?) {
        attachedHost = host
        hostChanged()
    }

    public func setPlayable(_ playable: Bool) {
        isPlayable = playable
        playbackChanged()
    }
}
