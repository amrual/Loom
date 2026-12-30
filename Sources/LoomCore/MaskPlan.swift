import Foundation
import LoomGeometry

public struct LoomPathOutlineSpec: Equatable {
    public let widths: [CGFloat]
    public let cap: LoomStrokeCap
    public let join: LoomStrokeJoin

    public init?(_ record: LoomRecord) {
        guard let value = record["outline"], value != .null else { return nil }
        let parsed = (value.asList ?? [value]).compactMap(\.asFiniteDouble).filter { $0 > 0 }.prefix(8).map { CGFloat($0) }
        guard !parsed.isEmpty else { return nil }
        widths = parsed
        cap = LoomStrokeCap(named: record["cap"]?.asString ?? "")
        join = LoomStrokeJoin(named: record["join"]?.asString ?? "")
    }
}
