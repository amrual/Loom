import LoomCore

final class LoomKeyframeMirror {
    let id: String
    private(set) weak var target: LoomKeyframeTarget?
    private(set) var applied: LoomKeyframes?
    private let options: (LoomTrust) -> LoomKeyframeMirrorOptions
    private var completion: (() -> Void)?

    init(id: String, target: LoomKeyframeTarget, options: @escaping (LoomTrust) -> LoomKeyframeMirrorOptions, completion: (() -> Void)?) {
        (self.id, self.target, self.options, self.completion) = (id, target, options, completion)
    }

    func show(_ frames: LoomKeyframes?, _ trust: LoomTrust) {
        guard let target, frames != applied else { return }
        applied = frames
        guard let frames else { return target.removeKeyframes() }
        let done = completion
        completion = nil
        target.applyKeyframes(frames, options(trust), completion: done)
    }
}

extension [LoomKeyframeMirror] {
    mutating func add(_ mirror: LoomKeyframeMirror, onto target: LoomKeyframeTarget, _ frames: LoomKeyframes?, _ trust: LoomTrust) -> Bool {
        stop(onto: target)
        append(mirror)
        mirror.show(frames, trust)
        return mirror.applied != nil
    }

    mutating func stop(onto target: LoomKeyframeTarget) {
        removeAll { mirror in
            guard mirror.target === target || mirror.target == nil else { return false }
            mirror.target?.removeKeyframes()
            return true
        }
    }

    mutating func sync(_ trust: LoomTrust, _ frames: (String) -> LoomKeyframes?) {
        removeAll { $0.target == nil }
        for mirror in self { mirror.show(frames(mirror.id), trust) }
    }
}

private extension LoomKeyframeMirrorOptions {
    init(_ trust: LoomTrust, flipped: Bool, holdsLastFrame: Bool, completesWhenCut: Bool) {
        let limits = LoomLimits.of(trust)
        self.init(flipped: flipped, maximumDuration: limits.duration, maximumRepeats: limits.repeats, maximumBlur: Double(limits.blur), holdsLastFrame: holdsLastFrame, completesWhenCut: completesWhenCut)
    }
}

public extension LoomPageView {
    @discardableResult
    func playKeyframes(of id: String, onto target: LoomKeyframeTarget, flipped: Bool = true, holdsLastFrame: Bool = false, completesWhenCut: Bool = false, completion: (() -> Void)? = nil) -> Bool {
        #if LOOM_PORTABLE
        let track = (self as? LoomView)?.keyframes(of: id)
        #else
        updateNow()
        guard !id.isEmpty, var reply = rowSession?.handle?.observe([.string("keyframes"), .string(id)]), let value = reply.value() else { return false }
        let track = LoomKeyframes.parse(value)
        #endif
        guard let frames = track else { return false }
        target.applyKeyframes(frames, .init(rowSession?.trust ?? .app, flipped: flipped, holdsLastFrame: holdsLastFrame, completesWhenCut: completesWhenCut), completion: completion)
        return true
    }
}

#if LOOM_PORTABLE
extension LoomView {
    func keyframes(of id: String) -> LoomKeyframes? {
        return element(id: id)?.style.keyframes
    }

    @discardableResult
    public func mirrorKeyframes(of id: String, onto target: LoomKeyframeTarget, flipped: Bool = true, holdsLastFrame: Bool = false, completesWhenCut: Bool = false, completion: (() -> Void)? = nil) -> Bool {
        let frames = keyframes(of: id), mirror = LoomKeyframeMirror(id: id, target: target, options: {
            .init($0, flipped: flipped, holdsLastFrame: holdsLastFrame, completesWhenCut: completesWhenCut)
        }, completion: completion)
        return keyframeMirrors.add(mirror, onto: target, frames, trust)
    }

    public func stopMirroringKeyframes(onto target: LoomKeyframeTarget) { keyframeMirrors.stop(onto: target) }

    public func forgetKeyframeMirrors() { keyframeMirrors.removeAll() }

    func syncKeyframeMirrors(resolve: ((String) -> LoomKeyframes?)? = nil) {
        guard !keyframeMirrors.isEmpty else { return }
        keyframeMirrors.sync(trust, resolve ?? { self.element(id: $0, within: self.runtime.root)?.style.keyframes })
    }
}
#endif
