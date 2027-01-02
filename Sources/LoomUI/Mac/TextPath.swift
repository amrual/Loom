import CLoomBridge
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

final class TextPathLetters {
    struct Cluster {
        let layer: CALayer
        let distance: CGFloat
        var copy: Int = 0
    }

    let container: CALayer
    let clusters: [Cluster]
    private let boxSerial: UInt64
    private let color: CGColor
    private let size: CGSize
    private let scale: CGFloat
    private var state = LoomTextPathLayout.State()
    let moves: Bool
    var placed: LoomTextPathSpec? { state.placed }
    var carried: CGFloat { state.carried }
    private let layout: LoomTextPathSpec

    func builtFor(_ spec: LoomTextPathSpec) -> Bool { layout.sameLayout(as: spec) }

    static let maxClusters = LoomTextPathLayout.maxClusters
    static let animationKey = LoomTextPathLayout.animationKey

    init?(box: TextBox, spec: LoomTextPathSpec, color: CGColor, bounds: CGRect, scale rawScale: CGFloat, inset: Insets, align: Align,
          space: CGColorSpace, host: CALayer, animate: Bool, carried: CGFloat) {
        guard let atlas = LoomGlyphAtlas.make(box: box, color: color, bounds: bounds, scale: rawScale, inset: inset, align: align, space: space, limit: TextPathLetters.maxClusters) else { return nil }
        let layerScale = max(1, rawScale)
        let container = LetterLayer()
        container.frame = bounds
        container.contentsScale = layerScale
        let glyphs = zip(atlas.glyphs, atlas.cells).map { g, cell in
            let origin = box.origins.indices.contains(g.line) ? box.origins[g.line] : .zero
            return LoomVectorGlyph(line: Int64(g.line), location: Int64(g.unit), frame: cell.frame.tokenRect.pathVectorRect, origin: (origin.x, origin.y))
        }
        let text = LoomVectorTextBox(lines: Int64(box.lines.count), height: box.size.height, origin: (atlas.at.x, atlas.at.y), is_centered: spec.centered)
        guard let plan = state.place(spec: spec, bounds: bounds, animate: animate, carried: carried,
                                     now: host.convertTime(CACurrentMediaTime(), from: nil), box: text, pens: Self.pens(box), glyphs: glyphs) else { return nil }
        var clusters: [Cluster] = []
        clusters.reserveCapacity(plan.placements.count)
        for copy in 0..<spec.copies {
            for item in plan.layouts {
                let cell = atlas.cells[item.glyph]
                let layer = LetterLayer()
                layer.contents = atlas.image
                layer.contentsScale = layerScale
                layer.contentsRect = cell.contents.tokenRect
                layer.bounds = CGRect(origin: .zero, size: cell.frame.tokenRect.size)
                layer.anchorPoint = CGPoint(x: item.anchor.0, y: item.anchor.1)
                container.addSublayer(layer)
                clusters.append(Cluster(layer: layer, distance: item.distance, copy: copy))
            }
        }
        layout = spec
        self.container = container
        self.clusters = clusters
        boxSerial = box.serial
        self.color = color
        size = bounds.size
        scale = rawScale
        moves = animate
        show(plan)
    }

    func matches(_ box: TextBox, _ color: CGColor, _ size: CGSize, _ scale: CGFloat) -> Bool {
        boxSerial == box.serial && size == self.size && scale == self.scale && CFEqual(color, self.color)
    }

    typealias PenKey = LoomTextPathLayout.PenKey
    typealias Pen = LoomTextPathLayout.Pen

    static func pens(_ box: TextBox) -> [PenKey: Pen] {
        var out: [PenKey: Pen] = [:]
        var lineStart: CGFloat = 0
        for (index, line) in box.lines.enumerated() {
            for cluster in line.clusters(in: box.string) {
                out[PenKey(line: index, location: cluster.location)] = Pen(x: cluster.extent.minX, advance: max(0, cluster.extent.maxX - cluster.extent.minX), lineStart: lineStart)
            }
            lineStart += line.metrics.width
        }
        return out
    }

    func travelled(_ spec: LoomTextPathSpec, on host: CALayer? = nil) -> CGFloat? {
        state.travelled(spec: spec, now: (host ?? container).convertTime(CACurrentMediaTime(), from: nil))
    }

    func place(_ spec: LoomTextPathSpec, bounds: CGRect) {
        guard state.placed != spec else { return }
        let letters = clusters.map { LoomVectorCluster(distance: $0.distance, copy: Int64($0.copy)) }
        guard let plan = state.place(spec: spec, bounds: bounds, animate: moves, carried: 0,
                                     now: container.convertTime(CACurrentMediaTime(), from: nil), clusters: letters) else { return }
        show(plan)
    }

    private func show(_ plan: LoomTextPathLayout.PlacementPlan) {
        LoomLayerTransaction.begin(animated: false)
        for (c, at) in zip(clusters, plan.placements) {
            c.layer.position = at.point
            c.layer.transform = CATransform3DMakeRotation(at.angle, 0, 0, 1)
            c.layer.removeAnimation(forKey: TextPathLetters.animationKey)
            c.layer.removeAnimation(forKey: LoomTextPathLayout.rotationAnimationKey)
        }
        if let animation = plan.animation, let begin = state.animatedFrom {
            let points = animation.points.map { NSValue(point: $0) }
            let angles = animation.angles.map { NSNumber(value: $0) }
            let times = animation.keyTimes.map { NSNumber(value: $0) }
            for (c, timeOffset) in zip(clusters, animation.timeOffsets) {
                let move = CAKeyframeAnimation("position", values: points, times: times)
                let turn = CAKeyframeAnimation("transform.rotation.z", values: angles, times: times)
                for a in [move, turn] {
                    a.duration = animation.duration
                    a.repeatCount = .infinity
                    a.beginTime = begin
                    a.timeOffset = timeOffset
                    a.isRemovedOnCompletion = false
                }
                c.layer.add(move, forKey: TextPathLetters.animationKey)
                c.layer.add(turn, forKey: LoomTextPathLayout.rotationAnimationKey)
            }
        }
        LoomLayerTransaction.commit()
    }

    func remove() {
        container.removeFromSuperlayer()
    }
}
