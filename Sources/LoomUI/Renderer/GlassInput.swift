import CLoomHost
import Foundation
import LoomCore

extension Screen {
    public func segmentFrames(of e: Element) -> [CGRect] {
        if drawsRustPage { return hostedPage?.segmentFrames(of: e) ?? [] }
        return []
    }

    public func scrollsTitles(_ e: Element) -> Bool {
        guard e.kind == .segments else { return false }
        if drawsRustPage { return hostedPage?.scrollsTitles(e) == true }
        return false
    }

    func pressGlass(_ e: Element, _ p: CGPoint) {
        pressOutsideGlass(e, at: p)
        endGlassPull(animated: false)
        guard !reducesMotion, case let .glass(target) = LoomGlassTouchPlan.answer(to: e) else { return }
        glassPull = LoomGlassPull(on: target, at: p) { [weak painter] in
            painter?.setExternalGlassPress($0, to: $1 ?? .identity, timing: $2.timing)
            return painter != nil
        }
    }

    func dragPress(_ e: Element, to p: CGPoint) {
        painter.leftPress = pressedHit(e, at: p) == nil ? e : nil
        if case .outside = LoomGlassTouchPlan.answer(to: e), !holdsSwitch { dragOutsideGlass(to: p) }
        glassPull?.drag(to: p)
    }

    private func endGlassPull(animated: Bool) {
        guard let pull = glassPull else { return }
        glassPull = nil
        pull.end(animated: animated)
    }

    func releaseGlass() {
        releaseOutsideGlass()
        endGlassPull(animated: true)
    }

    func cancelGlass() {
        for child in nested.values { child.cancelGlass() }
        releaseOutsideGlass()
        let pulled = glassPull != nil
        endGlassPull(animated: true)
        if pulled { requestHostFrame(173) }
    }
}
