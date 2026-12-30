import CLoomBridge
import Foundation

public typealias LoomMovingMask = LoomMaskBand

extension LoomMaskBand {
    public init?(_ mask: Value, width: CGFloat, at time: Double) {
        switch mask {
        case let .string(name):
            self = loom_mask_sample(name, name.utf8.count, width, time, .nan, .nan, .nan)
        case let .record(fields):
            guard let name = fields["value"]?.text else { return nil }
            self = loom_mask_sample(name, name.utf8.count, width, time,
                                    fields["band"]?.asDouble ?? .nan, fields["alpha"]?.asDouble ?? .nan, fields["period"]?.asDouble ?? .nan)
        default: return nil
        }
        if rest == 0 { return nil }
    }

    public func alpha(at x: CGFloat) -> CGFloat { loom_mask_alpha(self, x) }
}
