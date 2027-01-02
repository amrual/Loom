import Foundation; import LoomApp; import LoomCore; import LoomGeometry

public struct LoomFlightLaunch {
    public var id: String, frame: CGRect, cornerRadius: CGFloat
    public var snapshot: LoomPixelImage?, snapshotFrame: CGRect?, anchors: [String: CGPoint]
    public var parks: Bool, timeout: Double, drop: LoomFlightDrop
    public weak var conceals: LoomHostLayer?

    public init(id: String, frame: CGRect, cornerRadius: CGFloat = 0, snapshot: LoomPixelImage? = nil, snapshotFrame: CGRect? = nil,
                anchors: [String: CGPoint] = [:], parks: Bool = false, timeout: Double = 1, drop: LoomFlightDrop = .fade, conceals: LoomHostLayer? = nil) {
        (self.id, self.frame, self.cornerRadius) = (id, frame, cornerRadius)
        (self.snapshot, self.snapshotFrame, self.anchors) = (snapshot, snapshotFrame, anchors)
        (self.parks, self.timeout, self.drop, self.conceals) = (parks, timeout, drop, conceals)
    }

    public var isVisible: Bool { frame.width > 0 && frame.height > 0 }
}

extension LoomRustSession {
    package func flightSource(_ name: String, in root: Element?) -> (Element, CGRect)? {
        guard let root, root === self.root, var reply = handle?.observe([.string("flightSource"), .string(name), .string("mount")]),
              let frame = reply.rect(), let id = reply.integer(8), reply.isAtEnd, let source = projectedElement(instance: id) else { return nil }
        return (source, frame)
    }
}
