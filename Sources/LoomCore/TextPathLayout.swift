import CLoomBridge
import Foundation
import LoomBridge
import LoomGeometry

extension CGRect {
    package var pathVectorRect: LoomVectorRect { LoomVectorRect(x: origin.x, y: origin.y, width: size.width, height: size.height) }
}

public enum LoomTextPathLayout {
    public static let maxClusters = 2000
    public static let animationKey = "loom.alongPath"
    public static let rotationAnimationKey = "loom.alongPath.rotation"

    public struct PenKey: Hashable {
        public let line: Int
        public let location: Int

        public init(line: Int, location: Int) {
            self.line = line
            self.location = location
        }
    }

    public struct Pen: Equatable {
        public let x: CGFloat
        public let advance: CGFloat
        public let lineStart: CGFloat

        public init(x: CGFloat, advance: CGFloat, lineStart: CGFloat) {
            self.x = x
            self.advance = advance
            self.lineStart = lineStart
        }
    }

    public struct StaticPlacement: Equatable {
        public let point: CGPoint
        public let angle: CGFloat
    }

    public struct AnimationPlan: Equatable {
        public let steps: Int
        public let duration: Double
        public let points: [CGPoint]
        public let angles: [Double]
        public let keyTimes: [Double]
        public let timeOffsets: [Double]
    }

    public struct PlacementPlan {
        public let carried: CGFloat
        public let placements: [StaticPlacement]
        public let animation: AnimationPlan?
        package let layouts: ArraySlice<LoomVectorLayout>
    }

    public struct State: Equatable {
        public private(set) var placed: LoomTextPathSpec?
        public private(set) var carried: CGFloat = 0
        public private(set) var animatedFrom: Double?

        public init() {}

        public func travelled(spec: LoomTextPathSpec, now: Double) -> CGFloat? {
            guard placed == spec, spec.speed > 0, let from = animatedFrom else { return nil }
            return carried + CGFloat(now - from) * spec.speed
        }

        package mutating func place(spec: LoomTextPathSpec, bounds: CGRect, animate: Bool, carried incomingCarried: CGFloat,
                                    now: @autoclosure () -> Double, clusters: [LoomVectorCluster] = [], box: LoomVectorTextBox = .init(),
                                    pens: [PenKey: Pen] = [:], glyphs: [LoomVectorGlyph] = []) -> PlacementPlan? {
            guard placed != spec, (1...8).contains(spec.copies) else { return nil }
            let rect = spec.rect ?? CGRect(origin: .zero, size: bounds.size)
            let input = LoomVectorTextPath(rect: rect.pathVectorRect, radius: spec.radius, offset: spec.offset,
                                           speed: spec.speed, inset: spec.inset, copies: Int64(spec.copies))
            let keys = pens.map { LoomVectorPen(line: Int64($0.key.line), location: Int64($0.key.location), x: $0.value.x,
                                                advance: $0.value.advance, line_start: $0.value.lineStart) }
            var layouts = [LoomVectorLayout](repeating: .init(), count: glyphs.count)
            let plan = loom_vector_plan(input, animate, incomingCarried, box, keys, keys.count, glyphs, glyphs.count,
                                        spec.tracking, clusters, clusters.count, &layouts, layouts.count)
            let count = clusters.count + plan.layouts * spec.copies
            guard plan.state == LOOM_BRIDGE_DONE, var reader = (try? plan.samples.bytes()).map({ LoomRustReader($0) }),
                  let samples = reader.items(minimum: 32, { r -> (CGPoint, Double, Double)? in
                      guard let x = r.double(), let y = r.double(), let angle = r.double(), let time = r.double() else { return nil }
                      return (CGPoint(x: x, y: y), angle, time)
                  }), samples.count == count + plan.frames else { return nil }
            placed = spec; carried = plan.carried; animatedFrom = nil
            let places = samples.prefix(count), placements = places.map { StaticPlacement(point: $0.0, angle: $0.1) }
            var animation: AnimationPlan?
            if plan.frames > 0 {
                let track = samples.dropFirst(count)
                animatedFrom = now()
                animation = AnimationPlan(steps: plan.frames - 1, duration: plan.duration, points: track.map(\.0),
                                          angles: track.map(\.1), keyTimes: track.map(\.2), timeOffsets: places.map(\.2))
            }
            return PlacementPlan(carried: self.carried, placements: placements, animation: animation, layouts: layouts.prefix(plan.layouts))
        }
    }
}
