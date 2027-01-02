import Foundation
import LoomGeometry

public struct LoomWindowLimits: Equatable {
    public var minimum = CGSize.zero
    public var maximum = CGSize(width: CGFloat.infinity, height: CGFloat.infinity)
    public var aspectRatio = CGSize.zero

    public init() {}

    public var isOnlyLeast: Bool { maximum == Self().maximum && (aspectRatio.width <= 0 || aspectRatio.height <= 0) }

    public func settled(_ frame: CGRect, from start: CGRect?) -> CGRect {
        var args: [Value] = [
            .string("windowLimits"),
            .double(Double(minimum.width)), .double(Double(minimum.height)),
            .double(Double(maximum.width)), .double(Double(maximum.height)),
            .double(Double(aspectRatio.width)), .double(Double(aspectRatio.height)),
            .double(Double(frame.minX)), .double(Double(frame.minY)),
            .double(Double(frame.width)), .double(Double(frame.height)),
        ]
        if let start {
            args.append(contentsOf: [.double(Double(start.minX)), .double(Double(start.minY)), .double(Double(start.width)), .double(Double(start.height))])
        } else {
            args.append(.null)
        }
        guard var reader = loomPageAsk(args),
              let x = reader.double(), let y = reader.double(), let w = reader.double(), let h = reader.double() else { return frame }
        return CGRect(x: x, y: y, width: w, height: h)
    }
}
