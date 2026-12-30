import CLoomBridge
import Foundation

public struct LoomStepOption: Equatable {
    public let title: String
    public let image: String
    public let label: String

    public static func read(_ steps: Value) -> [LoomStepOption] {
        (steps.asList ?? []).map { step in
            guard case let .record(fields) = step else { return LoomStepOption(title: step.text, image: "", label: step.text) }
            let title = fields["title"]?.text ?? ""
            return LoomStepOption(title: title, image: fields["image"]?.text ?? "", label: fields["label"]?.text ?? title)
        }
    }

    public static func markers(_ value: Value) -> [CGFloat] {
        guard let list = value.asList, list.count == 2, let low = list[0].asDouble, let high = list[1].asDouble else { return [] }
        return [CGFloat(low), CGFloat(high)]
    }
}

public struct LoomStepSliderGeometry {
    public let count: Int
    let track: LoomStepTrack

    public init(size: CGSize, count: Int, insets: Insets, titled: Bool, markerWidths: [CGFloat], scale: CGFloat) {
        self.count = count
        let edges = LoomStepEdges(leading: insets.leading, trailing: insets.trailing, top: insets.top, bottom: insets.bottom)
        let markers = markerWidths.map { Double($0) }
        track = loom_step_track(LoomVectorPoint(x: size.width, y: size.height), count, edges, titled, markers, markers.count, scale)
    }

    static func rect(_ r: LoomControlRect) -> CGRect { CGRect(x: r.x, y: r.y, width: r.width, height: r.height) }

    public static func index(of value: Double, count: Int) -> Int { loom_step_index(value, count) }

    public var stepRects: [CGRect] { (0..<track.count).map { Self.rect(loom_step_rect(track, $0)) } }
}
