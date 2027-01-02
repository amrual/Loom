import Foundation
import LoomCore
import LoomGeometry

public enum LoomHostedLayersPlan {
    enum SourceChange: Equatable { case none, keepsPlayer, replaces }

    static func sourceChange(from old: String?, to new: String, isPlayback: Bool) -> SourceChange {
        guard old != new else { return .none }
        guard isPlayback, let previous = old.flatMap(LoomMediaSource.init), let next = LoomMediaSource(new),
              previous.identity == next.identity else { return .replaces }
        return .keepsPlayer
    }

    static func shouldNotifyPlayable(current: Bool?, next: Bool, retriggersWhenPlaying: Bool) -> Bool {
        next != current || (next && retriggersWhenPlaying)
    }

    static func syncLayer(_ hosted: LoomHostedLayer, element: LoomMediaSlot, bounds: CGRect, previousSize: CGSize?, scale: CGFloat,
                          space: LoomColorSpace, theme: LoomTheme, curve: () -> LoomCurve? = { nil }) {
        if let motion = hosted as? LoomHostedMotionLayer {
            if previousSize != bounds.size {
                let resizeCurve = previousSize == nil ? nil : curve().flatMap { $0.duration > 0 ? $0 : nil }
                motion.resize(to: bounds.size, curve: resizeCurve)
            }
        } else if hosted.mountLayer.frame != bounds {
            hosted.mountLayer.frame = bounds
        }
        hosted.update(element, size: bounds.size, scale: scale, space: space, theme: theme)
    }
}
