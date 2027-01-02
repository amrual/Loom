import CLoomBridge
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
    func hostMedia(_ e: LoomMediaSlot, _ l: LoomLayer) {
        let key = e.image
        let change = LoomHostedLayersPlan.sourceChange(from: l.hostedKey, to: key, isPlayback: l.hosted is LoomHostedPlaybackLayer)
        if change == .keepsPlayer { l.hostedKey = key }
        if change == .replaces {
            detachHosted(l)
            l.hosted = key.hasPrefix("frames:") ? LoomFramesLayer() : hostedLayers?(e)
            l.hostedKey = key
            if let h = l.hosted {
                l.insertSublayer(h.layer, at: 0)
                h.mount(in: hostView)
                if h is LoomHostedMotionLayer { motionHosts.add(l) }
                if h.playsMedia {
                    if h.playbackVisibleAncestorID != nil {
                        viewportPlaybackHosts.add(l)
                    } else {
                        addPlayingHost(l)
                    }
                    onInlineMedia?()
                }
            }
        }
        guard let h = l.hosted else { dataHostedLayers[l] = nil; return }
        dataHostedLayers[l] = LoomMediaSource(key)?.isData == true ? e : nil
        LoomLayerTransaction.begin(animated: false)
        let previous = l.hostedSize
        l.hostedSize = l.bounds.size
        LoomHostedLayersPlan.syncLayer(h, element: e, bounds: l.bounds, previousSize: previous, scale: scale, space: space, theme: theme)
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
        for (l, e) in dataHostedLayers {
            guard let h = l.hosted, LoomMediaSource(e.image)?.dataID == dataID else { continue }
            h.update(e, size: l.bounds.size, scale: scale, space: space, theme: theme)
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
        dataHostedLayers[l] = nil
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
        var plan = LoomHostedClip()
        plan.frame = LoomControlRect(frame)
        plan.flipsY = view.isFlipped != isFlipped
        plan.overflows = control.drawsOutsideFrame
        let viewports = control.clipsToScrollViewport
        var paths: [CGPath] = []
        var owners: [ObjectIdentifier] = []
        var ancestor = first
        while let candidate = ancestor {
            ancestor = candidate.parent
            guard let clip = clip(of: candidate, viewports: viewports) else { continue }
            var corners = clip == .viewport ? nil : LoomCornerRadii(candidate.style.corners, fallback: candidate.style.cornerRadius)
            let fallback = clip == .viewport ? 0 : candidate.style.cornerRadius
            plan.bounds = LoomControlRect(candidate.frame)
            plan.corners.0 = Double(corners?.topLeading ?? fallback)
            plan.corners.1 = Double(corners?.topTrailing ?? fallback)
            plan.corners.2 = Double(corners?.bottomLeading ?? fallback)
            plan.corners.3 = Double(corners?.bottomTrailing ?? fallback)
            plan.unlimited = corners?.masked == true
            plan.continuous = corners?.continuous == true
            _ = loom_layer_tracks(nil, 0, LoomLayerSurface(), nil, 0, nil, nil, nil, nil, 0, nil, LoomRowEvent(), nil, nil, &plan, nil, nil, nil, 0)
            if case let .record(spec) = candidate.style.mask, let data = spec["path"]?.asString,
               let path = LoomPathData.path(data) {
                var transform = CGAffineTransform(a: 1, b: 0, c: 0, d: plan.scaleY, tx: plan.local.x, ty: plan.pathY)
                if let localPath = path.copy(using: &transform) {
                    paths.append(localPath)
                    owners.append(ObjectIdentifier(candidate))
                }
            }
            guard plan.adds else { continue }
            let local = plan.local.tokenRect
            if plan.flipsY, var flipped = corners {
                flipped.topLeading = plan.corners.0
                flipped.topTrailing = plan.corners.1
                flipped.bottomLeading = plan.corners.2
                flipped.bottomTrailing = plan.corners.3
                corners = flipped
            }
            paths.append(corners?.path(local) ?? CGPath(roundedRect: local, cornerWidth: plan.radius, cornerHeight: plan.radius, transform: nil))
            owners.append(ObjectIdentifier(candidate))
        }
        let maskName = LoomNativeFollow.clipMaskName
        let host = view.layer
        if !paths.isEmpty {
            plan.finish = true
            plan.count = paths.count
            plan.layerRadius = host?.masksToBounds == true ? host?.cornerRadius ?? .nan : .nan
            _ = loom_layer_tracks(nil, 0, LoomLayerSurface(), nil, 0, nil, nil, nil, nil, 0, nil, LoomRowEvent(), nil, nil, &plan, nil, nil, nil, 0)
            if plan.drawn { paths = [] }
        }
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
            if plan.rounded, shapesContinuousClip(mask, plan.smooth.tokenRect, radius: plan.singleRadius) {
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
        var slot = LoomSlotPlayback()
        slot.anchorX = anchor.x
        slot.anchorY = anchor.y
        slot.height = height
        slot.frame = frameTime
        slot.mediaNow = CACurrentMediaTime()
        if span[4] != 0 { slot.wallNow = Date().timeIntervalSince1970 }
        slot.begin = span[0]
        slot.media = span[4]
        slot.width = width
        slot.kind = kind
        slot.flipped = isFlipped
        slot.flips = flips
        var n = [Double](repeating: 0, count: rows.count / 8)
        let reply = loom_layer_tracks(rows, rows.count, LoomLayerSurface(), nil, 0, nil, nil, nil, nil, 0, nil, LoomRowEvent(), nil, nil, nil, nil, &slot, &n, n.count)
        guard reply.state == LOOM_BRIDGE_DONE else { return }
        let times = n.prefix(count).map(NSNumber.init(value:))
        let starts = stride(from: count, to: n.count, by: width)
        let played: [(CALayer?, String, [Any])]
        switch kind {
        case 9:
            played = [(layer, "opacity", n.dropFirst(count).map(NSNumber.init(value:)))]
        case 6:
            played = [(layer, "transform", starts.map { i in
                NSValue(caTransform3D: CATransform3D(m11: n[i], m12: n[i+1], m13: n[i+2], m14: n[i+3], m21: n[i+4], m22: n[i+5], m23: n[i+6], m24: n[i+7],
                                                    m31: n[i+8], m32: n[i+9], m33: n[i+10], m34: n[i+11], m41: n[i+12], m42: n[i+13], m43: n[i+14], m44: n[i+15]))
            })]
        case 7:
            let rects = starts.map { CGRect(x: n[$0], y: n[$0 + 1], width: n[$0 + 2], height: n[$0 + 3]) }
            played = [(mask, "position", rects.map { NSValue(point: CGPoint(x: $0.midX, y: $0.midY)) }), (mask, "bounds", rects.map { NSValue(rect: $0) })]
            mask?.masksToBounds = true
        default:
            played = [(mask, "path", starts.map { i in
                let path = CGMutablePath()
                path.addLines(between: stride(from: i, to: i + width, by: 2).map { CGPoint(x: n[$0], y: n[$0 + 1]) })
                path.closeSubpath()
                return path
            })]
        }
        let start = slot.begin == 0 ? 0 : layer.convertTime(slot.begin, from: nil)
        for case let (target?, path, samples) in played {
            let animation = CAKeyframeAnimation(path, values: samples, times: times, seconds: span[1])
            animation.autoreverses = span[2] != 0
            animation.repeatCount = Float(span[3])
            animation.isRemovedOnCompletion = target === layer
            animation.fillMode = target === layer ? .backwards : .both
            animation.beginTime = start
            target.add(animation, forKey: Self.trackKey(path))
        }
    }
}
