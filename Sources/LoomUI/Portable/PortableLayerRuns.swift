#if LOOM_PORTABLE
import Foundation
import LoomApp; import LoomCore
import LoomCoreAnimation
import LoomNavigation

enum LoomRunProperty: UInt8 {
    case opacity, cornerRadius, borderWidth, position, bounds, transform, backgroundColor, borderColor, colors, locations, startPoint, endPoint
    case path, fillColor, strokeColor, lineWidth, miterLimit, strokeStart, strokeEnd, contents, transition
}

struct LoomRunPose {
    fileprivate struct Part: Equatable {
        let id: UInt8, overModel: UInt32, run: UInt64, numbers: [Double]

        static func == (a: Self, b: Self) -> Bool {
            (a.id, a.overModel, a.run) == (b.id, b.overModel, b.run) && a.numbers.elementsEqual(b.numbers) { $0.bitPattern == $1.bitPattern }
        }

        func color(at i: Int, over model: @autoclosure () -> LoomColor?) -> LoomColor {
            let sample = SIMD4(numbers[i], numbers[i + 1], numbers[i + 2], numbers[i + 3])
            guard overModel != 0, let model = model() else { return .loomSRGB(sample) }
            let base = LoomAnimatedValue.channels(model)
            return .loomSRGB(sample + SIMD4(Double(base[0]), Double(base[1]), Double(base[2]), Double(base[3])))
        }

        func callAsFunction(_ index: Int, over model: CGFloat = 0) -> CGFloat { CGFloat(numbers[index]) + (overModel >> index & 1 == 1 ? model : 0) }
    }

    fileprivate var parts: [Part] = []
    private(set) var contents: LoomPixelImage?, path: LoomShapePath?, arrival: LoomContentsFade?
    private(set) var transition: (image: LoomPixelImage?, frame: CGRect, part: CGFloat)?

    fileprivate mutating func add(_ part: Part, _ entries: [LoomLayerRuns.Entry]) {
        if let content = entries.first(where: { $0.id == part.run })?.content {
            let progress = part.numbers[0]
            switch content {
            case let .images(images): contents = images[min(images.count - 1, max(0, Int(progress)))]
            case let .paths(from, to): path = from.moved(to: to, by: CGFloat(progress)) ?? (progress < 1 ? from : to)
            case let .still(still): transition = (still?.image, still?.frame ?? .null, CGFloat(progress))
            case let .arrival(start):
                arrival = LoomContentsFade(start: start, progress: progress)
                return
            }
        }
        parts.append(part)
    }

    private func part(_ property: LoomRunProperty, uncovered: Bool = false) -> Part? {
        let id = property.rawValue
        return (uncovered ? nil : parts.first { $0.id == id | 0x80 }) ?? parts.first { $0.id == id }
    }

    func shows(_ property: LoomRunProperty) -> Bool { part(property) != nil }

    func number(_ property: LoomRunProperty, over model: CGFloat, in range: ClosedRange<CGFloat> = 0 ... .greatestFiniteMagnitude, uncovered: Bool = false) -> CGFloat? {
        part(property, uncovered: uncovered).map { min(range.upperBound, max(range.lowerBound, $0(0, over: model))) }
    }

    func color(_ property: LoomRunProperty, over model: LoomColor?) -> LoomColor? {
        part(property).map { $0.color(at: 0, over: model) }
    }

    func colors(over model: [LoomColor]?) -> [LoomColor]? {
        guard let part = part(.colors) else { return nil }
        let count = part.numbers.count / 4
        if part.overModel != 0, model?.count != count { return model ?? [] }
        return (0 ..< count).map { part.color(at: $0 * 4, over: model?[$0]) }
    }

    func locations(over model: [NSNumber]?) -> [Double]? {
        guard let part = part(.locations) else { return nil }
        guard part.overModel != 0 else { return part.numbers }
        guard let model, model.count == part.numbers.count else { return model?.map(\.doubleValue) ?? [] }
        return zip(part.numbers, model).map { $0 + $1.doubleValue }
    }

    func point(_ property: LoomRunProperty, over model: CGPoint) -> CGPoint? { part(property).map { CGPoint(x: $0(0, over: model.x), y: $0(1, over: model.y)) } }

    func rect(_ property: LoomRunProperty, over model: CGRect) -> CGRect? {
        part(property).map { CGRect(x: $0(0, over: model.minX), y: $0(1, over: model.minY), width: max(0, $0(2, over: model.width)), height: max(0, $0(3, over: model.height))) }
    }

    var transform: LoomTransform? { part(.transform).map { LoomTransform(a: $0(0), b: $0(1), c: $0(4), d: $0(5), tx: $0(12), ty: $0(13)) } }

    fileprivate var frame: [Double]? { parts.first { $0.id == 0x40 }?.numbers }
    var offset: CGPoint { frame.map { CGPoint(x: $0[0], y: $0[1]) } ?? .zero }
    var scale: CGSize { frame.map { CGSize(width: $0[2], height: $0[3]) } ?? CGSize(width: 1, height: 1) }
    var opacity: Double? { frame.flatMap { $0[4].isNaN ? nil : $0[4] } }
    var cornerRadius: Double? { frame.flatMap { $0[5].isNaN ? nil : $0[5] } }
}

public struct LoomContentsFade: Equatable {
    public let start, progress: Double
}

extension LoomTiming {
    var points: (Double, Double, Double, Double) {
        switch self {
        case let .bezier(a, b, c, d): return (a, b, c, d)
        case let .named(name): return LoomAnimationTiming.presetPoints[Int(LoomAnimationTiming.presetIndex(name))]
        }
    }
}

final class LoomLayerRuns: LoomHostMotionPlayer, LoomPlayedLayer {
    struct Options: OptionSet {
        let rawValue: UInt64
        static let completes = Options(rawValue: 1), additive = Options(rawValue: 2), stays = Options(rawValue: 4), repeats = Options(rawValue: 8)
        static let discrete = Options(rawValue: 16), fillsBefore = Options(rawValue: 32), fillsAfter = Options(rawValue: 64)
        fileprivate static let curve = Options(rawValue: 128), fromShown = Options(rawValue: 256), hasModel = Options(rawValue: 512), centered = Options(rawValue: 1024)
    }

    enum Content {
        case images([LoomPixelImage]), paths(LoomShapePath, LoomShapePath), still((image: LoomPixelImage, frame: CGRect)?), arrival(Double)
    }

    fileprivate struct Entry {
        let id: UInt64, key: String, width: Int, content: Content?
    }

    private weak var layer: SimpleLayer?
    private var place: UInt64?, entries: [Entry] = []
    private(set) var pose = LoomRunPose(), transitionEnd: Double?, tracks: [(UInt64, UInt8)] = []
    private var attached = false, alarm: Double?, nextEvent: Double?, flags: UInt64 = 0
    private var mask: (layer: SimpleLayer, rest: LoomKeyframeMask)?, holds = false, hasCompletion = false

    init(_ layer: SimpleLayer) { self.layer = layer }
    deinit { removeAll() }

    package var room: Int { entries.reduce(0) { $0 + 15 + 2 * max(16, $1.width) } }
    var keys: [String] { entries.map(\.key) }
    var moves: Bool { flags & 4 != 0 }
    var isWaiting: Bool { flags & 1 == 0 && (flags & 2 == 0 || layer?.isAttached != true) }
    var isTracked: Bool { !tracks.isEmpty }
    var movesIn: LoomHostWindow? { layer?.movesIn }

    func id(for key: String) -> UInt64? { entries.first { $0.key == key }?.id }

    func add(_ path: String, from: LoomAnimatedValue?, to: LoomAnimatedValue, _ curve: LoomCurve, _ options: Options = [], model: LoomAnimatedValue? = nil, content: Content? = nil, forKey key: String, completion: ((Bool) -> Void)? = nil) {
        let options = options.union(from == nil ? [.curve, .fromShown] : .curve)
        play(path, from.map { [$0, to] } ?? [to], options, model, content, key, completion) { $0.append(curve) }
    }

    func add(_ path: String, _ values: [LoomAnimatedValue], begin: Double, duration: Double, _ options: Options = [], track: LoomLayerTrack? = nil, content: Content? = nil, forKey key: String, completion: ((Bool) -> Void)? = nil) {
        play(path, values, options, nil, content, key, completion) { words in
            let times = track?.times ?? [], curves = track?.curves ?? []
            words.append(contentsOf: [begin.bitPattern, duration.bitPattern, (track?.offset ?? 0).bitPattern, UInt64(times.count)])
            words.append(contentsOf: times.lazy.map(\.bitPattern))
            words.append(UInt64(curves.count))
            for curve in curves { words.append(curve.points) }
            words.append(track?.whole == nil ? 0 : 1)
            if let whole = track?.whole { words.append(whole.points) }
        }
    }

    private func play(_ path: String, _ values: [LoomAnimatedValue], _ options: Options, _ model: LoomAnimatedValue?, _ content: Content?, _ key: String, _ completion: ((Bool) -> Void)?, timing: (inout [UInt64]) -> Void) {
        let model = model ?? (path.hasPrefix("transform") ? layer?.modelValue(of: "transform") : nil)
        var flags = options
        if model != nil { flags.insert(.hasModel) }
        if completion != nil { flags.insert(.completes) }
        if layer?.runs === self && layer?.anchorPoint == CGPoint(x: 0.5, y: 0.5) { flags.insert(.centered) }
        let timeline = LoomHostMotion.timeline, id = timeline.run(), old = self.id(for: key) ?? 0
        entries.append(Entry(id: id, key: key, width: values.lazy.map(\.width).max() ?? 0, content: content))
        attached = attached || layer?.runs === self && layer?.isAttached == true
        var words: [UInt64] = [3, LoomHostMotion.now().bitPattern, place ?? .max, old, id, flags.rawValue, UInt64(path.utf8.count)]
        for (index, byte) in path.utf8.enumerated() {
            if index & 7 == 0 { words.append(0) }
            words[words.count - 1] |= UInt64(byte) << (8 * (index & 7))
        }
        model?.write(to: &words)
        words.append(UInt64(values.count))
        for value in values { value.write(to: &words) }
        timing(&words)
        timeline.play(words, id, on: self, done: completion)
        if !entries.isEmpty { LoomHostMotion.play(self) }
    }

    fileprivate func play(_ frames: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, completion: ((Bool) -> Void)?) {
        guard let layer else { return }
        let frames = options.limited(frames)
        let now = LoomHostMotion.now(), size = layer.bounds.size, hasMask = frames.hasMask, flip = hasMask && layer.hasFlippedSublayers
        let plan = hasMask && layer.mask == nil ? LoomKeyframeMaskPlan(frames, bounds: CGRect(origin: .zero, size: size), ySign: flip ? -1 : 1, limit: LoomKeyframes.farthest) : nil
        let transform = LoomKeyframeMirrorSampling.transformPlan(for: frames, flippedSuperview: true)
        let mayUseWindow = frames.since == nil && now >= LoomHostMotion.latest && !frames.maskInverted && frames.values["rotation"] == nil && hasMask == (plan != nil)
        let timeline = LoomHostMotion.timeline, id = timeline.run(), end = options.holdsLastFrame && frames.autoreverse ? 0.0 : 1.0
        let numbers = [now, (frames.since ?? now) + frames.delay, max(0.001, frames.duration), frames.offset, Double(frames.repeatCount), end,
                       Double(layer.opacity), Double(size.width), Double(size.height)].map(\.bitPattern)
        let flags: UInt64 = (frames.autoreverse ? 1 : 0) | (mayUseWindow ? 2 : 0) | (flip ? 4 : 0)
        var words: [UInt64] = [6, numbers[0], id] + numbers[1...] + [flags]
        func add(_ values: [Double], _ times: [Double]?, _ name: String?) {
            words += [UInt64(values.count)] + values.map(\.bitPattern)
            guard !values.isEmpty else { return }
            let curves = frames.timings(for: name), times = times ?? []
            words += [UInt64(times.count)] + times.map(\.bitPattern) + [UInt64(curves.count)]
            for curve in curves { words.append(curve.points) }
        }
        for part in [\.x, \.y, \.scaleX, \.scaleY] as [KeyPath<LoomKeyframeMirrorSampling.TransformSample, Double>] {
            add(transform?.samples.map { $0[keyPath: part] } ?? [], transform?.times, transform?.track)
        }
        for name in ["opacity", "cornerRadius"] {
            let values = (frames.values[name] ?? []).map { $0.isFinite ? LoomKeyframeMirrorSampling.limited(name, $0) : $0 }
            add(values, frames.times(for: values.count), name)
        }
        for name in ["maskX", "maskY", "maskWidth", "maskHeight", "maskRadius"] {
            let values = plan?.samples[name]?.values ?? []
            add(values, frames.times(for: values.count), name)
        }
        if let plan {
            let clip = SimpleLayer()
            clip.name = LoomKeyframeMirrorSampling.maskName
            clip.cornerCurve = plan.isContinuous(on: layer.cornerCurve == .continuous) ? .continuous : .circular
            (clip.backgroundColor, clip.borderWidth) = (plan.inverted ? nil : .black, CGFloat(plan.ring))
            mask = (clip, plan.shown())
        }
        (holds, hasCompletion) = (options.holdsLastFrame, completion != nil)
        entries = [Entry(id: id, key: "", width: 0, content: nil)]
        timeline.play(words, id, on: self) { [weak self, weak layer, holds] finished in
            if finished, !holds, let self, let layer, layer.keyframes === self {
                layer.keyframes = nil
                layer.setNeedsDisplay()
            }
            if finished || options.completesWhenCut { completion?(finished) }
        }
        if let mask { layer.mask = mask.layer }
        if !entries.isEmpty { LoomHostMotion.play(self) }
    }

    var isUnattended: Bool { transitionEnd != nil && !holds && !hasCompletion }

    func restMask() {
        if let mask { mask.layer.show(mask.rest) }
        mask = nil
    }

    private func stop(_ id: UInt64) {
        guard let place else { return }
        LoomHostMotion.timeline.change([4, LoomHostMotion.now().bitPattern, place, id])
    }

    func remove(_ key: String) { if let id = id(for: key) { stop(id) } }
    func removeAll() { stop(.max) }
    func removeUnattended() { stop(.max - 1) }
    func cover() { stop(.max - 2) }
    func settle() { stop(0) }

    func turn(_ t: LoomTransform) {
        guard let place, pose.shows(.transform) else { return }
        LoomHostMotion.timeline.change([5, place] + [t.a, t.b, t.c, t.d, t.tx, t.ty].map { Double($0).bitPattern })
    }

    func leaveIfGone() {
        if layer == nil, hasCompletion { return }
        let inside = layer?.runs === self && layer?.isAttached == true, isLost = layer == nil || (attached && !inside)
        attached = inside
        if isLost { removeAll() }
    }

    func advance(to time: TimeInterval) -> Bool { !isWaiting || nextEvent != nil }

    package func show(_ words: ArraySlice<UInt64>) {
        let first = words.startIndex, sizes = words[first + 1], count = Int(sizes & 0xffff), number = { (at: Int) in Double(bitPattern: words[at]) }
        let ids = words[first + 4 ..< first + 4 + count]
        entries.removeAll { !ids.contains($0.id) }
        place = entries.isEmpty ? nil : words[first]
        flags = sizes >> 48
        nextEvent = number(first + 2).isNaN ? nil : number(first + 2)
        transitionEnd = number(first + 3).isNaN ? nil : number(first + 3)
        var at = ids.endIndex
        tracks = (0 ..< Int(sizes >> 32 & 0xffff)).map { (words[at + 2 * $0], UInt8(words[at + 2 * $0 + 1])) }
        at += 2 * tracks.count
        var next = LoomRunPose()
        while at < words.endIndex {
            let head = words[at], end = at + 2 + Int(head >> 8 & 0xff_ffff)
            next.add(.init(id: UInt8(head & 0xff), overModel: UInt32(head >> 32), run: words[at + 1], numbers: words[at + 2 ..< end].map { Double(bitPattern: $0) }), entries)
            at = end
        }
        if entries.isEmpty { LoomHostMotion.stop(self) }
        if let n = next.frame { mask?.layer.show(LoomKeyframeMask(rect: CGRect(x: n[6], y: n[7], width: n[8], height: n[9]), radius: n[10])) }
        let changes = next.parts != pose.parts
        if changes || next.arrival != pose.arrival {
            pose = next
            if changes { layer?.bump() }
            if !isTracked { layer?.redraw() }
        }
        if entries.isEmpty, layer?.runs === self { layer?.runs = nil }
        setAlarm()
    }

    private func setAlarm() {
        guard let next = nextEvent, next < alarm ?? .infinity else { return }
        alarm = next
        LoomHostMotion.later(min(3600, max(0.001, next - LoomHostMotion.now()))) { [weak self] in
            guard let self, self.alarm == next else { return }
            self.alarm = nil
            guard let window = self.layer?.shownWindow, let system = window.system else { return self.wake() }
            system.perform(in: window, self.wake)
        }
    }

    private func wake() {
        leaveIfGone()
        settle()
        if advance(to: LoomHostMotion.now()) { LoomHostMotion.play(self) } else { LoomHostMotion.stop(self) }
    }
}

extension SimpleLayer: LoomKeyframeTarget {
    package var windowRuns: [(UInt64, UInt8)] { runs == nil ? [] : windowFrames.filter { $0.1 != 6 } }
    package var windowFrames: [(UInt64, UInt8)] {
        guard (self as? LoomViewLayer)?.press == nil, (self as? LoomViewLayer)?.slotPose == nil, affineTransform.isIdentity,
              !isConcealed, !isBackfaceHidden, shownContent == nil else { return [] }
        if let runs { return keyframes == nil ? runs.tracks : [] }
        return keyframes?.tracks ?? []
    }

    public func applyKeyframes(_ frames: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, completion: (() -> Void)?) {
        play(frames, options, completion: completion.map { done in { _ in done() } })
    }

    func play(_ frames: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, completion: ((Bool) -> Void)?) {
        removeKeyframes()
        runs?.cover()
        let player = LoomLayerRuns(self)
        keyframes = player
        player.play(frames, options, completion: completion)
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
        current?.removeAll()
        setNeedsDisplay()
    }
}

extension LoomHostView: LoomKeyframeTarget {
    public func applyKeyframes(_ frames: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, completion: (() -> Void)?) { layer?.applyKeyframes(frames, options, completion: completion) }
    public func removeKeyframes() { layer?.removeKeyframes() }
}
#endif
