import AppKit
import CLoomBridge
import LoomCore
import LoomCoreAnimationCA

final class LoomFramesLayer: LoomHostedPlaybackLayer {
    static let reels = LoomReels<CGImage>(make: LoomFramesLayer.images)
    static var reducesMotion: () -> Bool = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
    static var lateness = 0.0

    let layer: CALayer = {
        let layer = CALayer()
        layer.contentsGravity = .resizeAspect
        layer.actions = ["opacity": NSNull(), "backgroundColor": NSNull(), "cornerRadius": NSNull(), "mask": NSNull(), "contents": NSNull(), "bounds": NSNull(), "position": NSNull()]
        return layer
    }()
    var onPlaybackEvent: ((Value) -> Void)?
    var playsMedia: Bool { true }

    private let number = LoomFramesLayer.reels.element()
    private var key: Substring = ""
    private var name = "", color: CGColor?
    private var view = LoomReelView()
    private var installedName = ""
    private var installedTint: CGColor?
    private var timer: Timer?
    private var outline: LoomImageRequestSlot<CGImage?>?
    private var ink: CGColor?
    private var outlineVisible = false

    deinit {
        timer?.invalidate()
        DispatchQueue.main.async { [number, key] in LoomFramesLayer.reels.forget(number, key: key) }
    }

    func update(_ element: LoomMediaSlot, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {
        show(element.image, size: size, scale: scale, tint: theme.color(element.foreground, default: "accent"), ink: theme.color(nil, default: "text"))
    }

    static func inline(_ source: String, after old: LoomInlineMedia?, size: CGSize, scale: CGFloat, tint: CGColor) -> LoomInlineMedia? {
        guard source.hasPrefix("frames:") else { return nil }
        let player = old as? LoomFramesLayer ?? LoomFramesLayer()
        player.show(source, size: size, scale: scale, tint: tint, ink: tint)
        return player
    }

    private func show(_ source: String, size: CGSize, scale: CGFloat, tint: CGColor, ink: CGColor) {
        view.changed = name != source
        if view.changed {
            if !name.isEmpty { LoomFramesLayer.reels.cancel(number, key: key) }
            key = source.dropFirst("frames:".count).prefix { $0 != ":" }
            name = source
        }
        view.resized = outline != nil && (view.scale != scale || layer.bounds.size != size || self.ink != ink)
        view.width = size.width
        view.height = size.height
        view.scale = scale
        color = tint
        self.ink = ink
        layer.frame = CGRect(origin: .zero, size: size)
        refresh()
    }

    func setPlayable(_ playable: Bool) {
        guard playable != view.shown else { return }
        view.shown = playable
        if !playable { layer.removeAnimation(forKey: kCATransition) }
        refresh()
    }

    private func refresh() {
        let reels = LoomFramesLayer.reels
        view.reduced = LoomFramesLayer.reducesMotion()
        view.same_source = name == installedName
        view.same_tint = color == installedTint
        let shown = reels.show(number, name: name, view: view)
        let plan = shown.plan
        view.changed = false
        view.resized = false
        timer?.invalidate()
        timer = nil
        if plan.cancel_outline { clearOutline() }
        if plan.clear {
            view.installed = .init()
            layer.removeAllAnimations()
            layer.contents = nil
        }
        var pictures = shown.pictures
        if let color, plan.tint, !pictures.isEmpty {
            pictures = reels.coloured(shown, color) { ImageLayer.tinted($0, color) } ?? []
        }
        let fades = !pictures.isEmpty && clearOutline()
        if !pictures.isEmpty {
            view.installed = plan.installation
            installedName = name
            installedTint = color
            if plan.installation.preview {
                layer.contents = pictures.first
            } else {
                show(pictures, shown)
            }
        }
        if pictures.isEmpty || plan.installation.preview {
            if plan.outline.kind != 0, outline == nil, let ink, let source = LoomFrames.source, source.providesOutlines,
               let key = LoomMediaSource(name)?.name {
                let slot = LoomImageRequestSlot<CGImage?>()
                outline = slot
                slot.load({ done in
                    source.outline(key, size: CGSize(width: Int(plan.width), height: Int(plan.height)), color: ink) { done($0, false) }
                }, deliver: { [weak self, style = plan.outline] image, _ in self?.displayOutline(image, ink: ink, style: style) })
            }
            let tinting = pictures.isEmpty && !shown.pictures.isEmpty
            reels.wait(number, key: tinting ? "" : key) { [weak self] in self?.refresh() }
        }
        if plan.wake > 0, !pictures.isEmpty || shown.pictures.isEmpty {
            let next = Timer(timeInterval: plan.wake + LoomFramesLayer.lateness, repeats: false) { [weak self] _ in self?.refresh() }
            RunLoop.main.add(next, forMode: .common)
            timer = next
        }
        if fades {
            let fade = CATransition()
            fade.type = .fade
            fade.duration = 0.2
            fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
            layer.add(fade, forKey: kCATransition)
        }
        for event in shown.events {
            DispatchQueue.main.async { [weak self, name] in
                if self?.name == name { self?.onPlaybackEvent?(event) }
            }
        }
        reels.pump()
    }

    @discardableResult private func clearOutline() -> Bool {
        guard let pending = outline else { return false }
        outline = nil
        pending.cancel()
        guard outlineVisible else { return false }
        outlineVisible = false
        layer.removeAnimation(forKey: "loom.outline")
        layer.mask = nil
        layer.opacity = 1
        layer.backgroundColor = nil
        layer.cornerRadius = 0
        layer.contents = nil
        return true
    }

    private func displayOutline(_ image: CGImage?, ink: CGColor, style: LoomReelOutline) {
        outlineVisible = true
        layer.contents = image
        if image == nil {
            layer.backgroundColor = ink
            layer.cornerRadius = style.radius
        }
        layer.opacity = 0.2
        guard style.seconds > 0 else { return }
        let animation: CAAnimation
        let target: CALayer
        if style.kind == 2 {
            let pulse = CAKeyframeAnimation(keyPath: "opacity")
            pulse.values = [0.2, 0.2, 0.48, 0.2, 0.2]
            let edge = style.edge
            pulse.keyTimes = [0, NSNumber(value: edge), 0.5, NSNumber(value: 1 - edge), 1]
            pulse.timingFunctions = Array(repeating: CAMediaTimingFunction(name: .easeOut), count: 4)
            (target, animation) = (layer, pulse)
        } else {
            let sweep = CAGradientLayer()
            let length = style.length
            sweep.frame = CGRect(x: style.from - length / 2, y: 0, width: length, height: layer.bounds.height)
            sweep.colors = [0.2, 0.48, 0.2].map { CGColor(gray: 0, alpha: $0) }
            sweep.startPoint = CGPoint(x: 0, y: 0.5)
            sweep.endPoint = CGPoint(x: 1, y: 0.5)
            sweep.locations = [0.5 - style.edge, 0.5, 0.5 + style.edge].map { NSNumber(value: Double($0)) }
            let move = CABasicAnimation(keyPath: "position.x")
            move.fromValue = style.from
            move.toValue = style.to
            layer.mask = sweep
            layer.opacity = 1
            (target, animation) = (sweep, move)
        }
        animation.duration = style.seconds
        animation.repeatCount = .infinity
        target.add(animation, forKey: "loom.outline")
    }

    private func show(_ pictures: [CGImage], _ shown: LoomReels<CGImage>.Shown) {
        let plan = shown.plan
        if !plan.reuse || (plan.piece == 0 && plan.current.count > 0 && layer.animation(forKey: "loom.frames") == nil) {
            layer.removeAllAnimations()
            let still = pictures[plan.rest]
            if layer.contents as AnyObject? !== still { layer.contents = still }
        } else if plan.piece == 0 { return }
        guard plan.current.count > 0 else { return }
        let now = layer.convertTime(CACurrentMediaTime(), from: nil)
        func play(_ track: LoomReelTrack) {
            let name = plan.piece == 0 ? "loom.frames" : "loom.frames.\(track.number)"
            guard layer.animation(forKey: name) == nil else { return }
            let range = track.start..<(track.start + track.count)
            let animation = CAKeyframeAnimation(keyPath: "contents")
            animation.values = plan.piece == 0 ? pictures : Array(pictures[range])
            var times = shown.frames[range].map { NSNumber(value: $0.time) }
            times.append(1)
            animation.keyTimes = times
            animation.calculationMode = .discrete
            animation.duration = track.duration
            animation.beginTime = now + track.offset
            if plan.piece == 0 {
                animation.repeatCount = plan.repeats
            } else {
                animation.fillMode = .forwards
                animation.isRemovedOnCompletion = false
            }
            layer.add(animation, forKey: name)
        }
        play(plan.current)
        if plan.following.count > 0 { play(plan.following) }
        guard plan.retire_before > 0 else { return }
        for key in layer.animationKeys() ?? [] where key.hasPrefix("loom.frames.") {
            if let number = UInt64(key.dropFirst("loom.frames.".count)), number < plan.retire_before {
                layer.removeAnimation(forKey: key)
            }
        }
    }

    private static func images(_ frames: LoomFrameBytes, width: Int, height: Int, count: Int) -> [CGImage]? {
        let size = frames.rowBytes.multipliedReportingOverflow(by: height)
        guard frames.rowBytes >= width * 4, !size.overflow, count > 0, frames.data.count / count == size.partialValue else { return nil }
        let pictures = (0..<count).compactMap { number -> CGImage? in
            let start = number * size.partialValue, row = width * 4
            let data = frames.rowBytes == row ? Data(frames.data[start..<start + size.partialValue]) : (0..<height).reduce(into: Data(capacity: row * height)) {
                $0.append(contentsOf: frames.data[start + $1 * frames.rowBytes..<start + $1 * frames.rowBytes + row])
            }
            return LoomBitmap.image(data, width: width, height: height, bytesPerRow: row, space: LoomRasterSpace.sRGB, bits: 8, format: LoomBitmap.bgra)
        }
        return pictures.count == count ? pictures : nil
    }
}

extension LoomFramesLayer: LoomInlineMedia {}

extension LoomHostedPlaybackLayer {
    func tell(_ runtime: @escaping () -> LoomRustSession?, as identity: UInt64) {
        onPlaybackEvent = { event in runtime()?.pageSession?.send([.int(3), .null, .int(36), .list([event]), .int(Int(truncatingIfNeeded: identity))]) }
    }
}
