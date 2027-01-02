import Foundation
import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA

public typealias LoomHostedLayerPlatform = LoomHostedContent

public extension LoomHostedLayer {
    var mountLayer: LoomHostLayer { layer }

    func mount(in host: LoomHost?) {
        let view = host?.appKitView
        if let host, view == nil, let provider = self as? LoomNativeContentProvider {
            provider.attached(to: host)
        } else {
            hosted(in: view)
        }
    }
}

extension LoomPageLayers {
    func hostMedia(_ e: Element, _ l: LoomLayer) {
        let key = e.style.image
        let change = LoomHostedLayersPlan.sourceChange(from: l.hostedKey, to: key, isPlayback: l.hosted is LoomHostedPlaybackLayer)
        if change == .keepsPlayer { l.hostedKey = key }
        if change == .replaces {
            detachHosted(l)
            l.hosted = key.hasPrefix("frames:") ? LoomFramesLayer() : hostedLayers?(e.slot)
            l.hostedKey = key
            if let h = l.hosted {
                l.insertSublayer(h.layer, at: 0)
                h.mount(in: hostView)
                if h is LoomHostedMotionLayer { motionHosts.add(l) }
                if let player = h as? LoomHostedPlaybackLayer {
                    player.onPlaybackEvent = { [weak self, weak l] event in
                        guard let self, let element = l?.owner else { return }
                        self.onMediaPlaybackEvent?(element, event)
                    }
                }
                if h.playsMedia {
                    if h.playbackVisibleAncestorID != nil {
                        viewportPlaybackHosts.add(l)
                    } else {
                        addPlayingHost(l)
                    }
                    inlineMediaAdded()
                }
            }
        }
        guard let h = l.hosted else { dataHostedLayers.remove(l); return }
        if LoomMediaSource(key)?.isData == true { dataHostedLayers.add(l) } else { dataHostedLayers.remove(l) }
        LoomLayerTransaction.begin(animated: false)
        let previous = l.hostedSize
        l.hostedSize = l.bounds.size
        LoomHostedLayersPlan.syncLayer(h, element: e.slot, bounds: l.bounds, previousSize: previous, scale: scale, space: space, theme: theme)
        LoomLayerTransaction.commit()
        if h is LoomHostedMotionLayer { showHosted(l, layerHostShown) }
    }

    func updateHostedVisibility() {
        guard motionHosts.count > 0 else { return }
        let shown = layerHostShown
        for l in motionHosts.allObjects { showHosted(l, shown) }
    }

    private func showHosted(_ l: LoomLayer, _ shown: Bool) {
        guard let motion = l.hosted as? LoomHostedMotionLayer, l.hostedShown != shown else { return }
        l.hostedShown = shown
        motion.setShown(shown)
    }

    func reloadHostedMedia(dataID: String) {
        LoomLayerTransaction.begin(animated: false)
        for l in dataHostedLayers.allObjects {
            guard let h = l.hosted, let e = l.owner, e.kind == .media, LoomMediaSource(e.style.image)?.dataID == dataID else { continue }
            h.update(e.slot, size: l.bounds.size, scale: scale, space: space, theme: theme)
        }
        LoomLayerTransaction.commit()
    }

    private func detachHosted(_ l: LoomLayer) {
        stopHosted(l)
        if let old = l.hosted?.layer, old.superlayer === l {
            old.retireFromSuperlayer()
        }
    }

    func unhost(_ l: LoomLayer) {
        detachHosted(l)
        (l.hosted, l.hostedKey) = (nil, nil)
        dataHostedLayers.remove(l)
    }

    private func stopHosted(_ l: LoomLayer) {
        l.hostedSize = nil
        if let motion = l.hosted as? LoomHostedMotionLayer {
            motionHosts.remove(l)
            if l.hostedShown {
                l.hostedShown = false
                if motion.layer.superlayer === l { motion.setShown(false) }
            }
        }
        removePlayingHost(l)
        guard let h = l.hosted, h.playsMedia else { return }
        activeHosts.remove(l)
        viewportPlaybackHosts.remove(l)
        if l.hostedPlaying {
            l.hostedPlaying = false
            if h.layer.superlayer === l { h.setPlayable(false) }
        }
    }

    func updateHostedPlayback(visible: CGRect?) {
        let tracked = Self.skipsStableHostedPlayback ? visible : nil
        let stable = tracked != nil && tracked == playbackViewport
        var hosts = stable ? unplacedHosts : activeHosts.allObjects
        if !stable, visible != nil { hosts += playingHosts.filter { !$0.hostedPlaying } }
        hostedPlaybackSkips &+= max(0, (visible == nil ? activeHosts.count : playingHosts.count) - hosts.count)
        playbackViewport = tracked
        unplacedHosts.removeAll(keepingCapacity: true)
        for layer in hosts {
            guard let hosted = layer.hosted, hosted.playsMedia else {
                removePlayingHost(layer)
                activeHosts.remove(layer)
                continue
            }
            var playable = false
            if let visible {
                if layer.hostedRect == nil {
                    let content = LoomHostedPlayback.attachedContent(of: layer, to: root, parent: { $0.superlayer }, isHidden: { $0.isHidden }, isContent: { _ in false })
                    layer.hostedRect = content.map { layer.convert(layer.bounds, to: $0) } ?? .null
                }
                let area = LoomHostedPlayback.area(visible, playing: layer.hostedPlaying)
                playable = FlatLevels.overlaps(layer.hostedRect ?? .null, area)
            }
            guard playable != layer.hostedPlaying else { continue }
            layer.hostedPlaying = playable
            if playable { activeHosts.add(layer) } else { activeHosts.remove(layer) }
            hosted.setPlayable(playable)
        }
    }
}

extension HostedClipPlan {
    static func clip(_ control: LoomNativeControl, at frame: CGRect, ancestors first: Element?, isFlipped: Bool) -> [ObjectIdentifier] {
        let view = control.view
        var plan = Self(frame: frame, flipsY: view.isFlipped != isFlipped, overflows: control.drawsOutsideFrame)
        let viewports = control.clipsToScrollViewport
        var paths: [CGPath] = []
        var owners: [ObjectIdentifier] = []
        var ancestor = first
        while let candidate = ancestor {
            ancestor = candidate.parent
            guard let clip = clip(of: candidate, viewports: viewports) else { continue }
            var corners = clip == .viewport ? nil : LoomCornerRadii(candidate.style.corners, fallback: candidate.style.cornerRadius)
            let maximum = clip == .viewport ? 0 : corners.map { max($0.topLeading, $0.topTrailing, $0.bottomLeading, $0.bottomTrailing) } ?? candidate.style.cornerRadius
            let rect = candidate.frame
            if case let .record(spec) = candidate.style.mask, let data = spec["path"]?.asString,
               let path = LoomPathData.path(data) {
                let place = plan.place(rect)
                var transform = CGAffineTransform(a: 1, b: 0, c: 0, d: place.scaleY, tx: place.origin.x, ty: place.origin.y)
                if let localPath = path.copy(using: &transform) {
                    plan.addPath()
                    paths.append(localPath)
                    owners.append(ObjectIdentifier(candidate))
                }
            }
            let uniform = corners.map { $0.topLeading == $0.topTrailing && $0.topLeading == $0.bottomLeading && $0.topLeading == $0.bottomTrailing } ?? true
            let radius = radius(maximum, in: rect.size, unlimited: corners?.masked == true)
            guard let local = plan.addBounds(rect, radius: radius, uniform: uniform, continuous: corners?.continuous ?? false) else { continue }
            if plan.flipsY, var flipped = corners {
                (flipped.topLeading, flipped.bottomLeading) = (flipped.bottomLeading, flipped.topLeading)
                (flipped.topTrailing, flipped.bottomTrailing) = (flipped.bottomTrailing, flipped.topTrailing)
                corners = flipped
            }
            paths.append(corners?.path(local) ?? CGPath(roundedRect: local, cornerWidth: radius, cornerHeight: radius, transform: nil))
            owners.append(ObjectIdentifier(candidate))
        }
        let maskName = LoomNativeFollow.clipMaskName
        let host = view.layer
        if let layer = host, layer.masksToBounds, plan.isDrawn(byCornerRadius: layer.cornerRadius) { paths = [] }
        guard !paths.isEmpty else {
            if host?.mask?.name == maskName { host?.mask = nil }
            return owners
        }
        view.wantsLayer = true
        guard let layer = host ?? view.layer, layer.mask == nil || layer.mask?.name == maskName else { return owners }
        LoomLayerTransaction.begin(animated: false)
        var parent = layer
        for path in paths {
            let mask = (parent.mask as? CAShapeLayer) ?? CAShapeLayer()
            if parent.mask !== mask {
                mask.name = maskName
                parent.mask = mask
            }
            mask.frame = CGRect(origin: .zero, size: frame.size)
            if let continuous = plan.continuous, shapesContinuousClip(mask, continuous.rect, radius: continuous.radius) {
                if mask.path != nil { mask.path = nil }
            } else {
                shapesContinuousClip(mask, nil, radius: 0)
                if mask.path != path { mask.path = path }
            }
            parent = mask
        }
        if parent.mask?.name == maskName { parent.mask = nil }
        LoomLayerTransaction.commit()
        return owners
    }

    @discardableResult
    private static func shapesContinuousClip(_ mask: CAShapeLayer, _ rect: CGRect?, radius: CGFloat) -> Bool {
        let existing = mask.sublayers?.first { $0.name == continuousClipName }
        guard let rect, #available(macOS 10.15, *) else {
            existing?.removeFromSuperlayer()
            return false
        }
        let shape = existing ?? CALayer()
        if existing == nil {
            shape.name = continuousClipName
            shape.backgroundColor = CGColor(gray: 0, alpha: 1)
            shape.cornerCurve = .continuous
            mask.addSublayer(shape)
        }
        if shape.frame != rect { shape.frame = rect }
        if shape.cornerRadius != radius { shape.cornerRadius = radius }
        return true
    }

    static let continuousClipName = "loom.clip.continuous"
}

extension LoomSlotTrack {
    static let trackKeys = ["transform", "position", "bounds", "path", "opacity"].map(trackKey)
    private static func trackKey(_ path: String) -> String { path == "opacity" ? LoomNativeFollow.keyPrefix + "slot.opacity" : "loom.slot." + path }

    func play(on layer: CALayer, mask: CALayer?, anchor: CGPoint, isFlipped: Bool, flips: Bool, height: CGFloat, frameTime: Double) {
        let (host, name) = [6: (layer, "transform"), 7: (mask, "position"), 9: (layer, "opacity")][kind] ?? (mask, "path")
        if host?.animation(forKey: Self.trackKey(name)) != nil { return }
        var played: [(CALayer?, String, [Any])] = []
        switch kind {
        case 9:
            played = [(layer, "opacity", values.map { NSNumber(value: $0[0]) })]
        case 6:
            played = [(layer, "transform", values.map { LoomTransform3D(loom: .list($0.map(Value.double))) ?? .identity }.map { NSValue(caTransform3D: .init($0.hostedViewPose(anchor: anchor, isFlipped: isFlipped))) })]
        case 7:
            let rects = values.map { CGRect(x: $0[0], y: flips ? height - $0[1] - $0[3] : $0[1], width: $0[2], height: $0[3]) }
            played = [(mask, "position", rects.map { NSValue(point: CGPoint(x: $0.midX, y: $0.midY)) }), (mask, "bounds", rects.map { NSValue(rect: $0) })]
            mask?.masksToBounds = true
        default:
            played = [(mask, "path", values.map { values in
                let path = CGMutablePath()
                path.addLines(between: stride(from: 0, to: values.count, by: 2).map { CGPoint(x: values[$0], y: flips ? height - values[$0 + 1] : values[$0 + 1]) })
                path.closeSubpath()
                return path
            })]
        }
        let (began, media) = (CACurrentMediaTime() + span[0] - (span[4] == 0 ? frameTime : Date().timeIntervalSince1970), span[4])
        let start = media > 0 ? media : (media < 0 || span[0] < frameTime ? began : 0)
        for case let (target?, path, samples) in played {
            let animation = CAKeyframeAnimation(path, values: samples, times: times.map(NSNumber.init(value:)), seconds: span[1])
            animation.autoreverses = span[2] != 0
            animation.repeatCount = Float(span[3])
            animation.isRemovedOnCompletion = target === layer
            animation.fillMode = target === layer ? .backwards : .both
            animation.beginTime = start == 0 ? 0 : layer.convertTime(start, from: nil)
            target.add(animation, forKey: Self.trackKey(path))
        }
    }
}
