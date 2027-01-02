import Foundation
import LoomGeometry

public enum LoomCaptureNodeKind: Equatable, Hashable, Sendable {
    case plain
    case shape
    case gradient
}

public enum LoomCaptureKeyPolicy {
    private static func ask(_ kind: Int, includeCornerCurve: Bool = false) -> [String] {
        var reader = loomPageAsk([.string("captureKeys"), .int(kind), .bool(includeCornerCurve)])
        return reader?.items({ $0.text() }) ?? []
    }

    public static var plainKeys: [String] { ask(0) }
    public static var shapeKeys: [String] { ask(3) }
    public static var gradientKeys: [String] { ask(4) }

    public static func keys(for kind: LoomCaptureNodeKind, includeCornerCurve: Bool) -> [String] {
        ask(kind == .plain ? 0 : kind == .shape ? 1 : 2, includeCornerCurve: includeCornerCurve)
    }
}

public struct LoomCaptureTraversal {
    public static let reach: CGFloat = 64

    public let stop: ObjectIdentifier
    public let skipped: Set<ObjectIdentifier>
    public let ancestors: Set<ObjectIdentifier>
    public var clip: CGRect?
    public var reached = false
    public var copied = 0

    public init(stop: ObjectIdentifier, skipped: Set<ObjectIdentifier>, ancestors: Set<ObjectIdentifier>, clip: CGRect? = nil) {
        self.stop = stop
        self.skipped = skipped
        self.ancestors = ancestors
        self.clip = clip
    }

    public mutating func recordCopied() { copied += 1 }

    public mutating func shouldStop(at id: ObjectIdentifier) -> Bool {
        var reader = loomPageAsk([.string("captureTraversal"), .string("stop"), .bool(reached), .bool(id == stop)])
        let stop = reader?.byte() == 1
        if stop { reached = true }
        return stop
    }

    public func excludes(
        id: ObjectIdentifier, isHidden: Bool, bounds: CGRect, masksToBounds: Bool, hasSublayers: Bool, localClip: CGRect?
    ) -> (skip: Bool, clip: CGRect?) {
        var args: [Value] = [
            .string("captureTraversal"), .string("excludes"),
            .bool(isHidden), .bool(skipped.contains(id)), .bool(ancestors.contains(id)),
            .double(Double(bounds.minX)), .double(Double(bounds.minY)), .double(Double(bounds.width)), .double(Double(bounds.height)),
            .bool(masksToBounds), .bool(hasSublayers)
        ]
        if let localClip {
            args.append(contentsOf: [.double(Double(localClip.minX)), .double(Double(localClip.minY)), .double(Double(localClip.width)), .double(Double(localClip.height))])
        } else {
            args.append(.null)
        }
        var reader = loomPageAsk(args)
        let skip = reader?.byte() == 1
        return (skip, skip ? nil : localClip)
    }
}

public enum LoomCaptureCanvasGeometry {
    public static func pixelSize(boundsSize: CGSize, scale: CGFloat) -> (width: Int, height: Int) {
        guard var reader = loomPageAsk([.string("captureCanvas"), .string("pixelSize"), .double(Double(boundsSize.width)), .double(Double(boundsSize.height)), .double(Double(scale))]),
              let w = reader.integer(8), let h = reader.integer(8) else { return (0, 0) }
        return (Int(bitPattern: UInt(truncatingIfNeeded: w)), Int(bitPattern: UInt(truncatingIfNeeded: h)))
    }

    public static func holderFrame(pixelWidth: Int, pixelHeight: Int, scale: CGFloat) -> CGRect {
        guard var reader = loomPageAsk([.string("captureCanvas"), .string("holderFrame"), .int(pixelWidth), .int(pixelHeight), .double(Double(scale))]),
              let x = reader.double(), let y = reader.double(), let w = reader.double(), let h = reader.double() else { return .zero }
        return CGRect(x: x, y: y, width: w, height: h)
    }
}
