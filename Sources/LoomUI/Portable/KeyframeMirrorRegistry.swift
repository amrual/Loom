import LoomCore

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
        element(id: id)?.style.keyframes
    }
}
#endif
