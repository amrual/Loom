@_exported import LoomGlassHosting
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

public typealias LoomSlotViewProvider = LoomViewProvider
public typealias LoomSlotHostProvider = LoomNativeHostProvider
public typealias LoomSlotResponderProvider = LoomResponderProvider

public extension LoomNativeControl {
    var mountHost: LoomHost { view }
}

extension LoomHost {
    func moveSlotFrame(to frame: CGRect, curve: LoomCurve?) {
        guard let curve, curve.duration > 0, let layer = hostLayer else {
            self.frame = frame
            return
        }
        LoomCurve.update(layer, properties: [.position, .bounds], curve: curve) { self.frame = frame }
    }
}

extension LoomViewSlot: LoomNativeHostProvider {}
extension LoomHostedControl: LoomNativeHostSlot {}

extension LoomHostedArtwork {
    public func containsPointer(exposed: Bool = true) -> Bool {
        guard let host, let window = host.window, let root = host.layer, layer.superlayer != nil else { return false }
        let location = window.mouseLocationOutsideOfEventStream, point = host.convert(location, from: nil)
        guard host.visibleRect.contains(point), layer.convert(layer.bounds, to: root).contains(point) else { return false }
        return !exposed || window.contentView?.hitTest(location)?.isDescendant(of: host) == true
    }
}
