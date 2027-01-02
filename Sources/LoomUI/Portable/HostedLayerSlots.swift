import Foundation
import LoomCore

public protocol LoomHostedLayer: LoomHostedLayerPlatform {
    var mountLayer: LoomHostLayer { get }
    func mount(in host: LoomHost?)
    func update(_ element: LoomMediaSlot, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme)
    var playsMedia: Bool { get }
    var playbackVisibleAncestorID: String? { get }
    var playsInBackgroundWindow: Bool { get }
    func setPlayable(_ playable: Bool)
}

public extension LoomHostedLayer {
    var playsMedia: Bool { false }
    var playbackVisibleAncestorID: String? { nil }
    var playsInBackgroundWindow: Bool { false }
    func setPlayable(_ playable: Bool) {}
}

public protocol LoomLayerProvider: LoomHostedLayer, LoomNativeContentProvider {}

public extension LoomLayerProvider {
    var mountLayer: LoomHostLayer { nativeContent }
}

public protocol LoomHostedPlaybackLayer: LoomHostedLayer {
    var onPlaybackEvent: ((Value) -> Void)? { get set }
}

public protocol LoomHostedHitShape: LoomHostedLayer {
    func takesPointer(at point: CGPoint) -> Bool
}

public protocol LoomHostedMotionLayer: LoomHostedLayer {
    func resize(to size: CGSize, curve: LoomCurve?)
    func setShown(_ shown: Bool)
}

public extension LoomHostedMotionLayer {
    func setShown(_ shown: Bool) {}
}

public typealias LoomHostedLayerFactory = (_ element: LoomMediaSlot) -> LoomHostedLayer?
public typealias LoomHostedLayerFilter = (_ element: LoomMediaSlot) -> Bool

public protocol LoomScrollPathContent: LoomHostedLayer {
    var scrollPaths: [(layer: LoomHostLayer, path: LoomScrollPath)] { get }
    var onScrollPathsChange: (() -> Void)? { get set }
    func pageDidRender()
}

public extension LoomScrollPathContent {
    func pageDidRender() {}
}
