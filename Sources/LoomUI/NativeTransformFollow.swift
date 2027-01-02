import CLoomBridge
import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

typealias LoomSlotPlay = (control: LoomNativeControl, pose: LoomTransform3D?, tracks: [LoomSlotTrack], anchor: CGPoint)

extension LoomPlatformView {
    func playTracks(_ next: [ObjectIdentifier: LoomSlotPlay], in playing: inout [ObjectIdentifier: LoomSlotPlay], frameTime: Double) {
        for (key, old) in playing {
            if old.pose != nil && next[key]?.pose == nil { applyNativePose(.identity, to: old.control) }
            if let new = next[key], new.tracks == old.tracks, abs(new.anchor.x - old.anchor.x) < 0.5, abs(new.anchor.y - old.anchor.y) < 0.5 { continue }
            let layer = old.control.view.layer, mask = layer?.mask
            for name in LoomSlotTrack.trackKeys { layer?.removeAnimation(forKey: name); mask?.removeAnimation(forKey: name) }
            mask?.masksToBounds = false
        }
        for item in next.values {
            if let pose = item.pose { applyNativePose(pose, to: item.control, anchor: item.anchor) }
            guard !item.tracks.isEmpty, let layer = item.control.view.layer else { continue }
            for track in item.tracks {
                track.play(on: layer, mask: layer.mask, anchor: item.anchor, isFlipped: isFlipped, flips: item.control.view.isFlipped != isFlipped,
                           height: item.control.view.bounds.height, frameTime: frameTime)
            }
        }
        playing = next
    }

    func applyNativePose(_ pose: LoomTransform3D, to control: LoomNativeControl, anchor: CGPoint? = nil) {
        let view = control.view
        if view.layer == nil { view.wantsLayer = true }
        guard let layer = view.layer else { return }
        var transform = CATransform3DIdentity
        if !pose.isIdentity {
            let pivot = anchor ?? nativeAnchor(of: control)
            var slot = LoomSlotPlayback()
            slot.anchorX = pivot.x
            slot.anchorY = pivot.y
            slot.flipped = isFlipped
            slot.model = (pose.m11, pose.m12, pose.m13, pose.m14, pose.m21, pose.m22, pose.m23, pose.m24,
                          pose.m31, pose.m32, pose.m33, pose.m34, pose.m41, pose.m42, pose.m43, pose.m44)
            let reply = loom_layer_tracks(nil, 0, LoomLayerSurface(), nil, 0, nil, nil, nil, nil, 0, nil, LoomRowEvent(), nil, nil, nil, nil, &slot, nil, 0)
            guard reply.state == LOOM_BRIDGE_DONE else { return }
            let m = slot.model
            transform = CATransform3D(m11: m.0, m12: m.1, m13: m.2, m14: m.3, m21: m.4, m22: m.5, m23: m.6, m24: m.7,
                                      m31: m.8, m32: m.9, m33: m.10, m34: m.11, m41: m.12, m42: m.13, m43: m.14, m44: m.15)
        }
        guard !CATransform3DEqualToTransform(layer.transform, transform) else { return }
        LoomLayerTransaction.still { layer.transform = transform }
    }

    func nativeAnchor(of control: LoomNativeControl) -> CGPoint {
        let view = control.view
        guard let layer = view.layer else { return .zero }
        let anchor = CGPoint(x: layer.anchorPoint.x, y: view.isFlipped ? layer.anchorPoint.y : 1 - layer.anchorPoint.y)
        return view.convert(LoomTransform3D.anchorPoint(anchor, in: view.bounds), to: self)
    }
}
