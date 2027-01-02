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

final class HostedPlaybackSlack {
    private let visible: CGRect
    private let paced: Bool
    private let generation = LoomLayer.geometryGeneration
    private weak var content: CALayer?
    private var range: LoomHostedRange?
    private var usable = true

    init(visible: CGRect, paced: Bool) {
        self.visible = visible
        self.paced = paced
    }

    func limit(_ rect: CGRect, inside: Bool, of area: CGRect, content: CALayer?, origin: CGPoint?) {
        guard usable, let content, let origin, range == nil || self.content === content else {
            usable = false
            return
        }
        self.content = content
        var limited = range ?? LoomHostedRange()
        limited.limit(rect, inside: inside, of: area, origin: origin)
        range = limited
    }

    func holds(visible: CGRect, paced: Bool, root: CALayer) -> Bool {
        guard usable, paced == self.paced, visible == self.visible, generation == LoomLayer.geometryGeneration else { return false }
        guard let range else { return true }
        guard let content, let origin = HostedPlaybackSlack.origin(of: content, in: root) else { return false }
        return range.contains(origin)
    }

    static func origin(of content: CALayer, in root: CALayer) -> CGPoint? {
        LoomHostedPlayback.scrollOrigin(zero: content.convert(CGPoint.zero, to: root), unit: content.convert(CGPoint(x: 1, y: 1), to: root))
    }
}

protocol LoomHostedMediaHost: LoomEffectHost {
    var hostedLayers: LoomHostedLayerFactory? { get }
    var space: LoomColorSpace { get }
    var motionHosts: NSHashTable<LoomLayer> { get }
    var viewportPlaybackHosts: NSHashTable<LoomLayer> { get }
    var dataHostedLayers: NSHashTable<LoomLayer> { get }
    var activeHosts: NSHashTable<LoomLayer> { get }
    var playingHosts: [LoomLayer] { get }
    var unplacedHosts: [LoomLayer] { get set }
    var onMediaPlaybackEvent: ((Element, Value) -> Void)? { get }
    var playsInBackgroundWindow: Bool { get set }
    var layerHostShown: Bool { get }
    var backgroundPlayback: Bool { get }
    var hostedStartDwell: CFTimeInterval { get }
    var hostedStartBudget: Int { get }
    var hostedStartClock: () -> CFTimeInterval { get }
    var hostedStartScans: Int { get set }
    var heldHostedStarts: Bool { get set }
    var activeSlack: HostedPlaybackSlack? { get set }
    var idleSlack: HostedPlaybackSlack? { get set }
    var hostedPlaybackSkips: Int { get set }
    var hostedPlaybackChecks: Int { get set }
    static var skipsStableHostedPlayback: Bool { get }
    func offersHostedLayer(_ e: Element) -> Bool
    func addPlayingHost(_ l: LoomLayer)
    func removePlayingHost(_ l: LoomLayer)
    func inlineMediaAdded()
}

extension LoomHostedMediaHost {
    func hostMedia(_ e: Element, _ l: LoomLayer) {
        let key = e.style.image
        let change = LoomHostedLayersPlan.sourceChange(from: l.hostedKey, to: key, isPlayback: l.hosted is LoomHostedPlaybackLayer)
        if change == .keepsPlayer { l.hostedKey = key }
        if change == .replaces {
            detachHosted(l)
            l.hosted = key.hasPrefix("frames:") ? LoomFramesLayer() : offersHostedLayer(e) ? hostedLayers?(e) : nil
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
                    if h.playsInBackgroundWindow { playsInBackgroundWindow = true }
                    if let ancestorID = h.playbackVisibleAncestorID {
                        l.hostedPlaybackAncestor = LoomHostedPlayback.visibleAncestor(of: e, id: ancestorID)
                        viewportPlaybackHosts.add(l)
                    } else {
                        addPlayingHost(l)
                        unplaceHost(l)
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
        LoomHostedLayersPlan.syncLayer(h, element: e, bounds: l.bounds, previousSize: previous, scale: scale, space: space, theme: theme)
        LoomLayerTransaction.commit()
        if h is LoomHostedMotionLayer { showHosted(l, hostsShown) }
    }

    var hostsShown: Bool {
        layerHostShown
    }

    func updateHostedVisibility() {
        guard motionHosts.count > 0 else { return }
        let shown = hostsShown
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
        dataHostedLayers.remove(l)
    }

    func stopHosted(_ l: LoomLayer) {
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
        l.hostedPlaybackAncestor = nil
        if l.hostedPlaying {
            l.hostedPlaying = false
            if h.layer.superlayer === l { h.setPlayable(false) }
        }
    }

    private func unplaceHost(_ l: LoomLayer) {
        l.hostedGeneration = -1
        if activeSlack != nil || idleSlack != nil, l.playingHostIndex != nil { unplacedHosts.append(l) }
    }

    func updateHostedPlayback(visible: CGRect?) {
        var scrollOrigins = LoomHostedScrollOrigins()
        var starts = LoomHostedStarts(dwell: visible == nil ? 0 : hostedStartDwell, budget: hostedStartBudget, clock: hostedStartClock)
        let dwell = starts.dwell
        var scansIdle = visible != nil
        if dwell > 0 {
            hostedStartScans &+= 1
            scansIdle = starts.budget > 0 && hostedStartScans % Self.idleHostScanInterval == 0
            if !scansIdle, activeHosts.count < playingHosts.count { heldHostedStarts = true }
        }
        let tracked = backgroundPlayback || !Self.skipsStableHostedPlayback ? nil : visible
        let activeHold = tracked.map { activeSlack?.holds(visible: $0, paced: dwell > 0, root: root) ?? false } ?? false
        let idleHold = tracked.map { idleSlack?.holds(visible: $0, paced: dwell > 0, root: root) ?? false } ?? false
        var hosts = activeHold ? unplacedHosts.filter(\.hostedPlaying) : activeHosts.allObjects
        if scansIdle { hosts += (idleHold ? unplacedHosts : playingHosts).filter { !$0.hostedPlaying } }
        hostedPlaybackSkips &+= max(0, (scansIdle ? playingHosts.count : activeHosts.count) - hosts.count)
        if !activeHold { activeSlack = tracked.map { HostedPlaybackSlack(visible: $0, paced: dwell > 0) } }
        if !idleHold { idleSlack = scansIdle ? tracked.map { HostedPlaybackSlack(visible: $0, paced: dwell > 0) } : nil }
        if scansIdle || idleSlack == nil { unplacedHosts.removeAll(keepingCapacity: true) }
        else { unplacedHosts.removeAll(where: \.hostedPlaying) }
        for l in hosts {
            guard let h = l.hosted, h.playsMedia else {
                removePlayingHost(l); activeHosts.remove(l); continue
            }
            var playable = false
            if backgroundPlayback, !h.playsInBackgroundWindow {
                playable = false
            } else if let visible {
                if l.hostedGeneration != LoomLayer.geometryGeneration {
                    l.hostedGeneration = LoomLayer.geometryGeneration
                    let content = Self.attachedScrollContent(l, to: root)
                    l.hostedScrollContent = content === root ? nil : content
                    l.hostedScrollID = l.hostedScrollContent.map(ObjectIdentifier.init)
                    l.hostedRect = content.map { l.convert(l.bounds, to: $0) } ?? .null
                }
                var rect = l.hostedRect
                var origin: CGPoint?
                if let id = l.hostedScrollID, !rect.isNull {
                    origin = scrollOrigins.origin(of: id) { l.hostedScrollContent.flatMap { HostedPlaybackSlack.origin(of: $0, in: root) } }
                    if let origin { rect = rect.offsetBy(dx: origin.x, dy: origin.y) }
                    else { rect = l.hostedScrollContent?.convert(rect, to: root) ?? .null }
                }
                hostedPlaybackChecks &+= 1
                let area = LoomHostedPlayback.area(visible, playing: l.hostedPlaying && dwell == 0)
                playable = FlatLevels.overlaps(rect, area)
                if !rect.isNull, l.hostedScrollID != nil {
                    let kept = LoomHostedPlayback.area(visible, playing: playable && dwell == 0)
                    (playable ? activeSlack : idleSlack)?.limit(rect, inside: playable, of: kept, content: l.hostedScrollContent, origin: origin)
                }
            }
            if !playable { l.hostedVisibleSince = 0 }
            guard playable != l.hostedPlaying else { continue }
            if playable, dwell > 0, !starts.admits(since: &l.hostedVisibleSince, leaves: false) {
                heldHostedStarts = true
                idleSlack = nil
                continue
            }
            l.hostedPlaying = playable
            if playable { activeHosts.add(l) } else { activeHosts.remove(l) }
            h.setPlayable(playable)
        }
    }

    static func attachedScrollContent(_ l: CALayer, to root: CALayer) -> CALayer? {
        LoomHostedPlayback.attachedContent(of: l, to: root, parent: { $0.superlayer }, isHidden: { $0.isHidden }, isContent: { _ in false })
    }

    static var idleHostScanInterval: Int { 3 }
}

extension HostedClipPlan {
    static func clip(_ control: LoomNativeControl, at frame: CGRect, ancestors first: Element?, isFlipped: Bool, plane: CALayer? = nil, cuts: [Shape] = [],
                           rectOf: (Element) -> CGRect?) -> [ObjectIdentifier] {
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
            guard let rect = rectOf(candidate) else { continue }
            if case let .record(spec) = candidate.style.mask, let data = spec["path"]?.asString,
               let path = (candidate.renderObject as? CALayer).map({ ($0.mask as? LoomPathMask).flatMap { $0.lineWidth == 0 ? $0.path : nil } }) ?? LoomPathData.path(data) {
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
        for cut in cuts {
            guard let local = plan.addBounds(cut.rect, radius: cut.radius, uniform: true, continuous: false) else { continue }
            paths.append(CGPath(roundedRect: local, cornerWidth: cut.radius, cornerHeight: cut.radius, transform: nil))
        }
        let maskName = LoomNativeFollow.clipMaskName
        if let plane {
            let radius = plan.frameRadius
            LoomLayerTransaction.still { (plane.cornerRadius, plane.masksToBounds) = (radius ?? 0, radius != nil) }
        }
        let host = plane ?? view.layer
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

    private func drawnStart(_ place: CALayer?, near time: Double) -> Double? {
        var found: Double?, next = place
        while let layer = next {
            for case let play as CAKeyframeAnimation in (layer.animationKeys() ?? []).compactMap(layer.animation) {
                let start = layer.convertTime(play.beginTime, to: nil)
                if abs(start - time) < abs((found ?? time + 0.1) - time) { found = start }
            }
            next = layer.superlayer
        }
        return found
    }

    func play(on layer: CALayer, mask: CALayer?, anchor: CGPoint, isFlipped: Bool, flips: Bool, height: CGFloat, place: CALayer?, frameTime: Double, stepped: Double) {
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
        let start = media > 0 ? media : media < 0 ? began : drawnStart(place, near: began) ?? (span[0] >= stepped ? 0 : began)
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
