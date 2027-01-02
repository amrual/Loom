import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

typealias LoomSlotPlay = (control: LoomNativeControl, place: CALayer?, pose: LoomTransform3D?, tracks: [LoomSlotTrack], anchor: CGPoint)

extension LoomPlatformView {
    func playTracks(_ next: [ObjectIdentifier: LoomSlotPlay], in playing: inout [ObjectIdentifier: LoomSlotPlay], frameTime: Double, stepped: Double, plane: (LoomNativeControl) -> CALayer? = { _ in nil }) {
        for (key, old) in playing {
            if old.pose != nil && next[key]?.pose == nil { applyNativePose(.identity, to: old.control) }
            if let new = next[key], new.tracks == old.tracks, abs(new.anchor.x - old.anchor.x) < 0.5, abs(new.anchor.y - old.anchor.y) < 0.5 { continue }
            let layer = old.control.view.layer, mask = (plane(old.control) ?? layer)?.mask
            for name in LoomSlotTrack.trackKeys { layer?.removeAnimation(forKey: name); mask?.removeAnimation(forKey: name) }
            mask?.masksToBounds = false
        }
        for item in next.values {
            if let pose = item.pose { applyNativePose(pose, to: item.control, anchor: item.anchor) }
            guard !item.tracks.isEmpty, let layer = item.control.view.layer else { continue }
            for track in item.tracks {
                track.play(on: layer, mask: (plane(item.control) ?? layer).mask, anchor: item.anchor, isFlipped: isFlipped, flips: item.control.view.isFlipped != isFlipped,
                           height: item.control.view.bounds.height, place: item.place, frameTime: frameTime, stepped: stepped)
            }
        }
        playing = next
    }

    func applyNativePose(_ pose: LoomTransform3D, to control: LoomNativeControl, anchor: CGPoint? = nil) {
        let view = control.view
        if view.layer == nil { view.wantsLayer = true }
        guard let layer = view.layer else { return }
        let transform = nativeLayerTransform(pose, for: control, anchor: anchor)
        guard LoomTransform3D(layer.transform) != transform else { return }
        LoomLayerTransaction.still { layer.transform = .init(transform) }
    }

    func nativeAnchor(of control: LoomNativeControl) -> CGPoint {
        let view = control.view
        guard let layer = view.layer else { return .zero }
        let anchor = CGPoint(x: layer.anchorPoint.x, y: view.isFlipped ? layer.anchorPoint.y : 1 - layer.anchorPoint.y)
        return view.convert(LoomTransform3D.anchorPoint(anchor, in: view.bounds), to: self)
    }

    func nativeLayerTransform(_ total: LoomTransform3D, for control: LoomNativeControl, anchor: CGPoint? = nil) -> LoomTransform3D {
        guard !total.isIdentity, control.view.layer != nil else { return .identity }
        return total.hostedViewPose(anchor: anchor ?? nativeAnchor(of: control), isFlipped: isFlipped)
    }
}
