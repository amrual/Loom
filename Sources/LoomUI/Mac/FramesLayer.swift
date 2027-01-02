import AppKit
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
    private var pixels = (width: 0, height: 0)
    private var isPlayable = false
    private var installed = ""
    private var timer: Timer?
    private var outline: LoomImageRequestSlot<CGImage?>?
    private var ink: CGColor?
    private var hasPicture = false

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
        let parts = source.split(separator: ":")
        if name != source {
            if !name.isEmpty { LoomFramesLayer.reels.cancel(number, key: key) }
            key = parts.dropFirst().first ?? ""
            if !hasPicture || !parts.contains("keep") {
                clearOutline()
                hasPicture = false
                stop()
                layer.contents = nil
            }
        }
        name = source
        color = parts.contains("tint") ? tint : nil
        func side(_ points: CGFloat) -> Int {
            let rounded = (points * scale).rounded()
            guard rounded.isFinite else { return Int(UInt32.max) }
            return Int(UInt32(exactly: max(1, rounded)) ?? UInt32.max)
        }
        let next = (side(size.width), side(size.height))
        if outline != nil, pixels != next || layer.bounds.size != size || self.ink != ink { clearOutline() }
        self.ink = ink
        pixels = next
        layer.frame = CGRect(origin: .zero, size: size)
        refresh()
    }

    func setPlayable(_ playable: Bool) {
        guard playable != isPlayable else { return }
        if !playable { clearOutline(); layer.removeAnimation(forKey: kCATransition) }
        isPlayable = playable
        refresh()
    }

    private func refresh() {
        let reels = LoomFramesLayer.reels
        let reduced = LoomFramesLayer.reducesMotion()
        var shown = reels.show(number, name: name, width: pixels.width, height: pixels.height, isShown: isPlayable, isReduced: reduced)
        timer?.invalidate()
        timer = nil
        if let preview = shown.preview, installed.isEmpty || installed == "outline" { shown.pictures = [preview] }
        var pictures = shown.pictures
        if let color, shown.isTintable, !pictures.isEmpty {
            let key = (color.components ?? []).map { String(Double($0).bitPattern) }.joined(separator: ",")
            pictures = reels.coloured(shown, key) { ImageLayer.tinted($0, color) } ?? []
        }
        let fades = !pictures.isEmpty && clearOutline()
        if !pictures.isEmpty { hasPicture = true }
        if pictures.isEmpty || shown.preview != nil {
            if let preview = pictures.first { (layer.contents, installed) = (preview, name) }
            if isPlayable, !hasPicture, outline == nil, shown.pictures.isEmpty, let ink, let source = LoomFrames.source, source.providesOutlines,
               pixels.width <= 2048, pixels.height <= 2048, let key = LoomMediaSource(name)?.name, !key.isEmpty, key.utf8.count <= 4096 {
                let slot = LoomImageRequestSlot<CGImage?>()
                outline = slot
                slot.load({ done in
                    source.outline(key, size: CGSize(width: pixels.width, height: pixels.height), color: ink) { done($0, false) }
                }, deliver: { [weak self] image, _ in self?.displayOutline(image, ink: ink, reduced: reduced) })
            }
            let tinting = pictures.isEmpty && !shown.pictures.isEmpty
            reels.wait(number, key: tinting ? "" : key) { [weak self] in self?.refresh() }
            if shown.isHeldBack { wake(in: 0.25) }
        } else {
            show(pictures, shown)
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
        guard installed == "outline" else { return false }
        installed = ""
        layer.removeAnimation(forKey: "loom.outline")
        layer.mask = nil
        layer.opacity = 1
        layer.backgroundColor = nil
        layer.cornerRadius = 0
        layer.contents = nil
        return true
    }

    private func displayOutline(_ image: CGImage?, ink: CGColor, reduced: Bool) {
        installed = "outline"
        layer.contents = image
        let width = layer.bounds.width
        if image == nil {
            layer.backgroundColor = ink
            layer.cornerRadius = min(4, min(width, layer.bounds.height) / 2)
        }
        layer.opacity = 0.2
        guard !reduced, width > 0 else { return }
        let animation: CAAnimation
        let target: CALayer
        if width <= 48 {
            let pulse = CAKeyframeAnimation(keyPath: "opacity")
            pulse.values = [0.2, 0.2, 0.48, 0.2, 0.2]
            let edge = Double(width / 2 / (width + 320))
            pulse.keyTimes = [0, NSNumber(value: edge), 0.5, NSNumber(value: 1 - edge), 1]
            pulse.timingFunctions = Array(repeating: CAMediaTimingFunction(name: .easeOut), count: 4)
            (target, animation) = (layer, pulse)
        } else {
            let sweep = CAGradientLayer()
            let length = 2 * (width + 320)
            sweep.frame = CGRect(x: -160 - length / 2, y: 0, width: length, height: layer.bounds.height)
            sweep.colors = [0.2, 0.48, 0.2].map { CGColor(gray: 0, alpha: $0) }
            sweep.startPoint = CGPoint(x: 0, y: 0.5)
            sweep.endPoint = CGPoint(x: 1, y: 0.5)
            sweep.locations = [0.5 - 160 / length, 0.5, 0.5 + 160 / length].map { NSNumber(value: Double($0)) }
            let move = CABasicAnimation(keyPath: "position.x")
            move.fromValue = -160
            move.toValue = width + 160
            layer.mask = sweep
            layer.opacity = 1
            (target, animation) = (sweep, move)
        }
        animation.duration = 1.5
        animation.repeatCount = .infinity
        target.add(animation, forKey: "loom.outline")
    }

    private func show(_ pictures: [CGImage], _ shown: LoomReels<CGImage>.Shown) {
        let key = "\(name) \(shown.numbers.first ?? 0) \(pictures.count) \(color?.components ?? [])"
        let end = shown.passes > 0 ? shown.seconds * Double(shown.passes) - shown.elapsed : .infinity
        guard shown.seconds > 0, shown.piece > 0 || pictures.count > 1 else {
            if shown.seconds > 0, end.isFinite { wake(in: end) }
            guard installed != key else { return }
            stop()
            installed = key
            if layer.contents as AnyObject? !== pictures.first { layer.contents = pictures.first }
            return
        }
        let now = layer.convertTime(CACurrentMediaTime(), from: nil), start = now - shown.elapsed
        if shown.piece == 0 {
            if end.isFinite { wake(in: end) }
            guard installed != key || layer.animation(forKey: "loom.frames") == nil else { return }
            stop()
            installed = key
            let animation = keyframes(pictures, times: (0...pictures.count).map(shown.time(of:)), begin: start)
            animation.repeatCount = shown.passes == 0 ? .infinity : Float(shown.passes)
            let still = shown.passes == 0 || name.split(separator: ":").contains("end=first") ? pictures.first : pictures.last
            if layer.contents as AnyObject? !== still { layer.contents = still }
            layer.add(animation, forKey: "loom.frames")
            return
        }
        let identity = "\(name) \(pixels) \(shown.piece) \(color?.components ?? [])"
        if installed != identity {
            layer.removeAllAnimations()
            installed = identity
            if layer.contents as AnyObject? !== pictures.first { layer.contents = pictures.first }
        }
        for part in 0..<2 {
            let from = part * shown.piece
            guard from < pictures.count else { break }
            let piece = Array(pictures[from..<min(from + shown.piece, pictures.count)])
            let number = shown.number + part
            let name = "loom.frames.\(number)"
            guard layer.animation(forKey: name) == nil else { continue }
            let first = number * shown.piece
            let times = (first...first + piece.count).map { shown.time(of: $0) - shown.time(of: first) }
            let animation = keyframes(piece, times: times, begin: start + shown.time(of: first))
            animation.fillMode = .forwards
            animation.isRemovedOnCompletion = false
            layer.add(animation, forKey: name)
        }
        for key in layer.animationKeys() ?? [] where key.hasPrefix("loom.frames.") {
            if let number = Int(key.dropFirst("loom.frames.".count)), number < shown.number - 1 {
                layer.removeAnimation(forKey: key)
            }
        }
        wake(in: min(shown.time(of: (shown.number + 1) * shown.piece) - shown.elapsed, end))
    }

    private func wake(in seconds: Double) {
        let next = Timer(timeInterval: max(0.01, seconds + 0.005) + LoomFramesLayer.lateness, repeats: false) { [weak self] _ in self?.refresh() }
        RunLoop.main.add(next, forMode: .common)
        timer = next
    }

    private func stop() {
        installed = ""
        layer.removeAllAnimations()
    }

    private func keyframes(_ pictures: [CGImage], times: [Double], begin: Double) -> CAKeyframeAnimation {
        let animation = CAKeyframeAnimation(keyPath: "contents")
        animation.values = pictures
        animation.keyTimes = times.map { NSNumber(value: $0 / times[pictures.count]) }
        animation.calculationMode = .discrete
        animation.duration = times[pictures.count]
        animation.beginTime = begin
        return animation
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
