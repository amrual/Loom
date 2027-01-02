import CLoomBridge
import Foundation

public struct LoomSlotFade: Equatable {
    package static let maskName = "loom.slotFade"
    public static let strengths: [Double] = [0, 1, 1, 0]

    private let top: Double
    private let bottom: Double
    public let curve: LoomCurve?

    public init?(_ mask: Value?) {
        guard case let .record(mask)? = mask, let stops = mask["verticalFade"]?.asList, stops.count == 2,
              let top = stops[0].asFiniteDouble, let bottom = stops[1].asFiniteDouble else { return nil }
        self.top = top
        self.bottom = bottom
        if let duration = mask["duration"]?.asFiniteDouble, duration > 0 {
            curve = LoomCurve(kind: .timing(mask["curve"]?.asString ?? "linear"), duration: duration, delay: 0)
        } else {
            curve = nil
        }
    }

    public var locations: [Double] { step(from: nil, shown: nil)?.to ?? [] }

    public static func hides(_ locations: [Double]) -> Bool { locations.count == strengths.count && (locations[1] > 0 || locations[2] < 1) }

    public func step(from placed: [Double]?, shown: @autoclosure () -> [Double]?) -> (from: [Double]?, to: [Double])? {
        var track = LoomGradientTrack(top: top, bottom: bottom, duration: curve?.duration ?? 0, first: .nan, start: 0, end: 0, last: 0, changes: false, moves: false)
        if let placed, placed.count == 4 {
            (track.first, track.start, track.end, track.last) = (placed[0], placed[1], placed[2], placed[3])
        }
        let reply = loom_layer_tracks(nil, 0, LoomLayerSurface(), nil, 0, nil, nil, nil, nil, 0, nil, LoomRowEvent(), &track, nil, nil, nil, nil, nil, 0)
        precondition(reply.state == LOOM_BRIDGE_DONE)
        guard track.changes else { return nil }
        return (track.moves ? shown() ?? placed : nil, [0, track.top, track.bottom, 1])
    }
}

public struct LoomSlotSurfacePlan: Equatable {
    public let corners: LoomCornerGeometry?
    public let cornerRadius: CGFloat
    public let masksToBounds: Bool
    public let continuousCorners: Bool
    public let fade: LoomSlotFade?

    public init(corners value: Value, cornerRadius fallback: CGFloat, mask: Value) {
        if case let .record(record) = value, let geometry = LoomCornerGeometry(value, fallback: fallback) {
            corners = geometry
            let radius = max(geometry.topLeading, geometry.topTrailing, geometry.bottomLeading, geometry.bottomTrailing)
            cornerRadius = radius
            masksToBounds = radius > 0
            continuousCorners = record["curve"]?.text == "continuous"
        } else {
            corners = nil
            cornerRadius = fallback
            masksToBounds = fallback > 0
            continuousCorners = false
        }
        fade = LoomSlotFade(mask)
    }

    public init(_ style: ElementStyle) {
        self.init(corners: style.corners, cornerRadius: style.cornerRadius, mask: style.mask)
    }
}
