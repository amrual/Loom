#if LOOM_PORTABLE
import Foundation
import LoomApp; import LoomCore
import LoomNavigation

public enum LoomHostedKeyframes {
    fileprivate static func play(_ track: LoomLayerTrack, _ values: [LoomAnimatedValue]? = nil, _ content: LoomLayerRuns.Content? = nil, on layer: SimpleLayer, key: String, at now: Double = LoomHostMotion.now(), completion: (() -> Void)? = nil) {
        var options: LoomLayerRuns.Options = []
        for (isOn, option) in [(track.isAdditive, .additive), (track.isDiscrete, .discrete), (track.repeats, .repeats), (track.fillsBefore, .fillsBefore), (track.fillsAfter, .fillsAfter), (track.stays, .stays)] as [(Bool, LoomLayerRuns.Options)] where isOn { options.insert(option) }
        layer.animationPlayer.add(track.path, values ?? track.values, begin: (track.since ?? now) + track.delay, duration: track.duration, options,
                                    track: track, content: content, forKey: track.key(key), completion: completion.map { done in { _ in done() } })
    }

    @discardableResult
    public static func run(_ value: Value, on layer: SimpleLayer, key: String, color: ((Double) -> LoomColor)? = nil, completion: (() -> Void)? = nil) -> Bool {
        let gradient = layer as? LoomGradientLayer
        let tracks = LoomLayerTrack.read(value, colors: gradient?.colors?.count, isShape: layer is LoomShapeLayer, isGradient: gradient != nil, mixesColor: color != nil).tracks
        for track in tracks {
            if track.path == "endPoint", case let .point(end)? = track.values.last { gradient?.endPoint = end }
            if track.path == "locations", case let .numbers(stops)? = track.values.last { gradient?.locations = stops.map { NSNumber(value: $0) } }
        }
        let now = LoomHostMotion.now()
        for (index, track) in tracks.enumerated() {
            let values = track.values.map { value -> LoomAnimatedValue in
                if track.isColor, let color, case let .number(part) = value { .color(color(part)) } else { value }
            }
            play(track, values, on: layer, key: key, at: now, completion: index == tracks.count - 1 ? completion : nil)
        }
        return !tracks.isEmpty
    }
}

public extension LoomHostedKeyframes {
    static func transition(_ spec: LoomRecord, on layer: SimpleLayer, key: String) {
        guard let track = LoomLayerTrack.read(.record(spec), isContents: true).tracks.first else { return }
        play(track, [.number(0), .number(1)], .still(LoomLayerRaster.snapshot(layer)), on: layer, key: key)
    }

    static func sequence(_ spec: LoomRecord, frames: [LoomPixelImage], on layer: SimpleLayer, key: String) {
        layer.removeAnimation(forKey: key)
        guard !frames.isEmpty else { layer.contents = nil; return }
        let (shown, tracks) = LoomLayerTrack.read(.record(spec), isContents: true, pictures: frames.count)
        layer.contents = frames[shown]
        for track in tracks { play(track, frames.indices.map { .number(CGFloat($0)) }, .images(frames), on: layer, key: key) }
    }
}

extension LoomNativeMotion {
    private static let exitEnd = "loom.retired"

    private static func isFlipped(_ view: LoomHostView) -> Bool { view.superview?.isFlipped ?? true }

    func appear(_ view: LoomHostView, level: Double?, springPivot: () -> CGPoint?) {
        guard let layer = view.layer else { return }
        for (key, track) in tracks(size: layer.bounds.size, anchor: layer.anchorPoint, flipped: Self.isFlipped(view), from: LoomTransform3D(affine: layer.affineTransform), opacity: level ?? Double(layer.opacity), springPivot: springPivot) {
            LoomHostedKeyframes.play(track, on: layer, key: key)
        }
    }

    func leave(_ view: LoomHostView, completion: @escaping () -> Void) {
        guard let layer = view.layer else { return completion() }
        let tracks = tracks(leaves: true, isEntering: Self.appearKeys.contains { layer.runs?.id(for: $0) != nil }, size: layer.bounds.size, anchor: layer.anchorPoint, flipped: Self.isFlipped(view), from: LoomTransform3D(affine: layer.affineTransform), opacity: Double(layer.opacity))
        guard let duration = tracks.lazy.map(\.track.duration).max() else { return completion() }
        for key in Self.appearKeys { layer.removeAnimation(forKey: key) }
        for (key, track) in tracks { LoomHostedKeyframes.play(track, on: layer, key: key) }
        layer.animationPlayer.add("expiry", [], begin: LoomHostMotion.now(), duration: duration, forKey: Self.exitEnd) { [weak layer] _ in
            for key in Self.exitKeys { layer?.removeAnimation(forKey: key) }
            completion()
        }
    }

    static func move(_ view: LoomHostView, to frame: CGRect, curve: LoomCurve?) { LoomViewSlot(view).move(to: frame, curve: curve) }

    static func stay(_ view: LoomHostView) {
        if view.wantsLayer { view.layer?.removeAnimation(forKey: exitEnd) }
    }
}
#endif
