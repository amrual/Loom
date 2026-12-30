#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation

public typealias LoomLayerPlaybackTarget = LoomKeyframePlaybackTarget<SimpleLayer>

final class LoomWindowCurves {
    let end: Double
    private var curves: [(LoomAnimationLayer, UInt8)] = []
    var tracks: [(UInt64, UInt8)] { curves.compactMap { layer, kind in layer.place.map { ($0, kind) } } }
    deinit { for (layer, _) in curves { LoomHostMotion.timeline.remove(layer) } }

    init?(_ poses: [LoomLayerKeyframes.Pose], _ times: [Double], _ start: Double, _ timing: LoomAnimationTiming, inset: [(CGFloat, CGFloat, CGFloat, CGFloat)] = []) {
        end = start + timing.duration
        guard timing.duration > 0, timing.duration.isFinite, timing.delay == 0 else { return nil }
        let sx = poses.map { Double($0.scale.width) }, sy = poses.map { Double($0.scale.height) }
        let channels: [(UInt8, [Double])] = [
            (0, poses.map { Double($0.offset.x) }), (1, poses.map { Double($0.offset.y) }), (2, poses.compactMap(\.opacity)),
            (sx == sy ? 5 : 7, sx), (8, sx == sy ? [] : sy), (6, poses.compactMap(\.cornerRadius)),
            (9, inset.map { Double($0.0) }), (10, inset.map { Double($0.1) }),
            (11, inset.map { Double($0.2) }), (12, inset.map { Double($0.3) })
        ]
        for (kind, values) in channels where !values.isEmpty && values.allSatisfy({ $0 == values[0] }) {
            if kind != 2 && kind != 6 && values[0] != ([5, 7, 8].contains(kind) ? 1 : 0) { return nil }
        }
        LoomHostMotion.timeline.commit(at: start) { transaction in
            for (kind, values) in channels where values.count == times.count && values.contains(where: { $0 != values[0] }) {
                let key: LoomAnimationProperty = kind == 2 ? .opacity : kind == 1 ? .positionY : .positionX
                var state = LoomLayerState()
                state[key] = values[0]
                let curve = LoomHostMotion.timeline.makeLayer(state)
                curves.append((curve, kind))
                transaction.set(curve, key, to: values.last!, timing: timing, keyframes: zip(times, values).dropFirst().dropLast().map(LoomAnimationKeyframe.init))
            }
        }
        if curves.isEmpty { return nil }
    }
}

final class LoomLayerKeyframes: LoomHostMotionPlayer {
    struct Pose: Equatable {
        var opacity: Double?, offset = CGPoint.zero
        var scale = CGSize(width: 1, height: 1), cornerRadius: Double?
    }

    private(set) var window: LoomWindowCurves?
    var isTracked: Bool { window != nil }
    weak var layer: SimpleLayer?
    var movesIn: LoomHostWindow? { layer?.movesIn }
    private(set) var pose = Pose(), moves: Bool, isOver = false
    private let sample: () -> (pose: Pose, ended: Bool)
    private let mask: LoomLayerKeyframeMask?, holdsLastFrame: Bool, completesWhenCut: Bool
    let transitionEnd: Double?
    private var completion: ((Bool) -> Void)?
    private let changed: () -> Void, ended: () -> Void

    init(_ frames: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, on layer: SimpleLayer, completion: (() -> Void)?, changed: @escaping () -> Void, ended: @escaping () -> Void) {
        let frames = LoomMotionLimits(duration: options.maximumDuration, repeats: options.maximumRepeats).limited(frames)
        let start = (frames.since ?? LoomHostMotion.now()) + frames.delay, clock = LoomKeyframeClock(frames, start: start)
        let tracks = Dictionary(uniqueKeysWithValues: frames.values.map { name, values in
            (name, LoomKeyframeTrack(values.map { $0.isFinite ? LoomKeyframeMirrorSampling.limited(name, $0) : $0 }, in: frames, named: name))
        })
        let transform = LoomKeyframeMirrorSampling.transformPlan(for: frames, flippedSuperview: true), opacity = Double(layer.opacity)
        let mask = LoomLayerKeyframeMask(frames, on: layer), end = options.holdsLastFrame && frames.autoreverse ? 0.0 : 1.0
        sample = {
            let progress = clock.progress(at: LoomHostMotion.now())
            mask?.show(at: progress ?? end)
            return (Self.pose(tracks, transform, over: opacity, at: progress ?? end), progress == nil)
        }
        self.mask = mask
        transitionEnd = frames.repeatCount == 0 && !frames.autoreverse ? LoomHostMotion.now() + clock.duration - clock.elapsed(at: LoomHostMotion.now()) : nil
        moves = tracks.keys.contains { $0 != "opacity" }
        (holdsLastFrame, completesWhenCut) = (options.holdsLastFrame, options.completesWhenCut)
        (self.completion, self.changed, self.ended) = (completion.map { done in { _ in done() } }, changed, ended)
        pose = sample().pose
        guard transitionEnd != nil, frames.since == nil, frames.delay == 0, frames.offset == 0, !frames.maskInverted,
              frames.timing == .named("linear"), frames.curves == nil, frames.trackCurves.isEmpty, !frames.hasMask || mask != nil,
              let n = frames.values.values.first?.count, (2...512).contains(n), frames.values.allSatisfy({
                  ["x", "y", "opacity", "scale", "scaleX", "scaleY", "cornerRadius", "maskWidth", "maskHeight", "maskX", "maskY"].contains($0.key)
                      && $0.value.count == n && $0.value.allSatisfy(\.isFinite)
              }) else { return }
        let times = frames.times ?? (0..<n).map { Double($0) / Double(n - 1) }
        guard times.count == n, times.first == 0, times.last == 1, zip(times, times.dropFirst()).allSatisfy(<) else { return }
        let poses = times.map { Self.pose(tracks, transform, over: opacity, at: $0) }
        window = LoomWindowCurves(poses, times, start, .named("linear", clock.duration), inset: mask?.insets(times, on: layer) ?? [])
    }

    init(for duration: Double, holds: Bool, _ look: @escaping (_ elapsed: Double) -> Pose, completion: ((Bool) -> Void)?, changed: @escaping () -> Void, ended: @escaping () -> Void) {
        let start = LoomHostMotion.now()
        sample = {
            let elapsed = LoomHostMotion.now() - start
            return (look(min(duration, max(0, elapsed))), elapsed >= duration)
        }
        (moves, holdsLastFrame, completesWhenCut, mask, transitionEnd) = (true, holds, true, nil, start + duration)
        (self.completion, self.changed, self.ended) = (completion, changed, ended)
        pose = sample().pose
    }

    func advance(to time: TimeInterval) -> Bool {
        guard layer != nil || completion != nil else { return false }
        let next = sample()
        if next.pose != pose {
            pose = next.pose
            if isTracked { layer?.bump() } else { changed() }
        }
        guard next.ended else { return true }
        (moves, isOver, window) = (false, true, nil)
        if !holdsLastFrame { ended() }
        takeCompletion()?(true)
        return false
    }

    var isUnattended: Bool { transitionEnd != nil && !holdsLastFrame && completion == nil }

    private func takeCompletion() -> ((Bool) -> Void)? { defer { completion = nil }; return completion }
    func cut() {
        LoomHostMotion.stop(self)
        if let done = takeCompletion(), completesWhenCut { done(false) }
    }

    func restMask() { mask?.show(at: .infinity) }

    private static func pose(_ tracks: [String: LoomKeyframeTrack], _ transform: LoomKeyframeMirrorSampling.TransformPlan?, over opacity: Double, at progress: Double) -> Pose {
        func value(_ name: String) -> Double? { tracks[name].map { $0.value(at: progress) }.flatMap { $0.isFinite ? LoomKeyframes.bounded($0) : nil } }
        let shown = transform?.sample(at: progress)
        let scale = CGSize(width: LoomKeyframes.bounded(shown?.scaleX ?? 1, else: 1), height: LoomKeyframes.bounded(shown?.scaleY ?? 1, else: 1))
        let offset = CGPoint(x: LoomKeyframes.bounded(shown?.x ?? 0), y: LoomKeyframes.bounded(shown?.y ?? 0))
        return Pose(opacity: value("opacity").map { min(1, max(0, $0)) * opacity }, offset: offset, scale: scale, cornerRadius: value("cornerRadius").map { max(0, $0) })
    }
}

extension SimpleLayer: LoomKeyframeTarget {
    package var windowRuns: [(UInt64, UInt8)] { runs == nil ? [] : windowFrames.filter { $0.1 != 6 } }
    package var windowFrames: [(UInt64, UInt8)] {
        guard (self as? LoomViewLayer)?.press == nil, (self as? LoomViewLayer)?.slotPose == nil, affineTransform.isIdentity,
              !isConcealed, !isBackfaceHidden, shownContent == nil else { return [] }
        if let runs { return keyframes == nil && runs.isTracked ? runs.tracks : [] }
        return keyframes?.window?.tracks ?? []
    }

    public func applyKeyframes(_ frames: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, completion: (() -> Void)?) {
        play { LoomLayerKeyframes(frames, options, on: self, completion: completion, changed: $0, ended: $1) }
    }

    func play(for duration: Double, holds: Bool, _ look: @escaping (_ elapsed: Double) -> LoomLayerKeyframes.Pose, completion: ((Bool) -> Void)? = nil) {
        play { LoomLayerKeyframes(for: duration, holds: holds, look, completion: completion, changed: $0, ended: $1) }
    }

    private func play(_ make: (_ changed: @escaping () -> Void, _ ended: @escaping () -> Void) -> LoomLayerKeyframes) {
        removeKeyframes()
        runs?.cover()
        let player = make({ [weak self] in self?.setNeedsDisplay() }, { [weak self] in self?.keyframes = nil; self?.setNeedsDisplay() })
        keyframes?.cut()
        (player.layer, keyframes) = (self, player)
        LoomHostMotion.play(player)
    }

    public func removeAllAnimations() {
        keyframes?.restMask()
        stopKeyframes()
        for key in ["opacity", "position"] { stopOwnMotion(forKey: key) }
        runs?.removeAll()
    }

    public func removeKeyframes() {
        if mask?.name == LoomKeyframeMirrorSampling.maskName { mask = nil }
        stopKeyframes()
    }

    private func stopKeyframes() {
        let current = keyframes
        keyframes = nil
        current?.cut()
        setNeedsDisplay()
    }
}

extension LoomHostView: LoomKeyframeTarget {
    public func applyKeyframes(_ frames: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, completion: (() -> Void)?) { layer?.applyKeyframes(frames, options, completion: completion) }
    public func removeKeyframes() { layer?.removeKeyframes() }
}
#endif
