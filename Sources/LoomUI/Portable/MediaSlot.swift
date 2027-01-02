import Foundation
import LoomCore

public typealias LoomMediaSlot = LoomCore.LoomMediaSlot

public protocol LoomFixedLayer: LoomLayerProvider {}
public extension LoomFixedLayer {
    func update(_ element: LoomMediaSlot, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {}
}

public protocol LoomFixedControl: LoomHostProvider {}
public extension LoomFixedControl {
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

public protocol LoomMountedControl: LoomNativeSlot, LoomHostProvider {
    func resizeSlot(to size: CGSize)
}

public extension LoomMountedControl {
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {
        applySlot(element)
        resizeSlot(to: element.frame.size)
    }
}
