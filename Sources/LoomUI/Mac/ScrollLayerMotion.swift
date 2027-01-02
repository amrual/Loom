import Foundation
import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA

public struct LoomGlidePath {
    public let times: [CFTimeInterval], offsets: [CGFloat], content: CALayer
}

extension LoomRowPins {
    private static let hopTiming = LoomCurve.timingFunction(LoomTiming.bezier(0.5, 1.0 + 0.4 / 3.0, 1, 1))

    func transform(for element: Element) -> LoomPluginTransform? {
        shift(for: element).map { LoomPluginLayerPose.scale(x: 1, y: 1, movedBy: CGPoint(x: 0, y: $0)) }
    }

    func hitTransform(for element: Element) -> LoomPluginTransform? { transform(for: element) }

    static func flightPath(of scroll: Element, page: LoomRustPage?) -> LoomGlidePath? {
        let key = "loom.scroll.jump"
        guard let content = page?.jumpLayer(scroll), let animation = content.animation(forKey: key) else { return nil }
        let end = animation.beginTime + animation.duration
        return LoomRowMotion.verticalFlight(on: content, key: key) { from, begin, progress in
            let span = end - begin
            let steps = span.isFinite && span > 0 ? Int(min(max(ceil(span * 120), 1), 12_000)) : 1
            let times = (0...steps).map { begin + span * Double($0) / Double(steps) }
            let offsets = times.map { CGFloat(-from * (1 - progress($0 - begin))) }
            return LoomGlidePath(times: times, offsets: offsets, content: content)
        }
    }

    func apply(_ move: LoomPinLayers.Movement, to layer: CALayer, shift: CGFloat) {
        let key = "loom.rowPin.hop"
        if glide == nil {
            follower.stop(layer)
            for name in layer.animationKeys() ?? [] where name.hasPrefix("loom.rowPin.") || name == "position" || name == "position.y" {
                layer.removeAnimation(forKey: name)
            }
        }
        if let hop = move.hop {
            let animation = LoomRowMotion.slide(from: CGPoint(x: 0, y: hop.distance), duration: hop.duration, timing: Self.hopTiming)
            layer.add(animation, forKey: key)
        }
        if let glide, !move.glide.isEmpty {
            follower.follow(layer, times: move.glide.map(\.time), values: move.glide.map(\.value), base: shift, content: glide.content)
        }
        if let first = move.release.first, let transition {
            let key: String
            if let slide = rowSlide, move.release.count == 2, first.time == 0, abs(first.value - slide.distance) < 0.01 {
                key = LoomRowMotion.positionKey
                layer.add(slide.animation, forKey: key)
            } else {
                key = nextMotionKey()
                layer.removeAnimation(forKey: LoomRowMotion.positionKey)
                let start = min(0, first.time)
                let animation = LoomRowMotion.verticalKeyframes(values: move.release.map { NSValue(point: CGPoint(x: 0, y: $0.value)) },
                                                                keyTimes: move.release.map { NSNumber(value: $0.time - start) }, duration: transition.duration)
                if start < 0 { animation.beginTime = layer.convertTime(CACurrentMediaTime(), from: nil) + start * transition.duration }
                animation.timingFunction = transition.timing
                layer.add(animation, forKey: key)
            }
            if changes.departing, releaseTrack == nil { releaseTrack = (layer, key) }
        }
    }
}

extension LoomView {
    func hostedLayers(in element: Element) -> [CALayer] {
        guard !natives.isEmpty else { return [] }
        return natives.compactMap { id, control in
            guard let owner = renderer.controls[id], owner === element || owner.isDescendant(of: element) || rustPage?.isPinned(id, by: element) == true else { return nil }
            return control.view.layer
        }
    }
}

extension LoomGlideFollower {
}

extension CALayer {
    static let listMoveEntrance = "loom.listMove.enter"

    func fadeInListMove(curve: LoomCurve) {
        if (animation(forKey: "appear") as? CABasicAnimation)?.keyPath == "opacity" {
            removeAnimation(forKey: "appear")
        }
        let fade = curve.animation(keyPath: "opacity", from: 0, to: opacity)
        fade.beginTime = convertTime(CACurrentMediaTime(), from: nil)
        add(fade, forKey: CALayer.listMoveEntrance)
    }
}

extension LoomView {
    var screenRate: Int? { window?.screen?.loomMaximumFramesPerSecond }
    public var displayRate: Int? { screenRate }

    public func isGliding(_ e: Element) -> Bool { rustScrollSurface && layerScroll?.gliding === e }

    public func animatedScrollOffset(of e: Element) -> CGFloat? {
        rustScrollSurface ? rustPage?.jump(e).map { CGFloat($0.value) } : nil
    }

    public func scrollContentLayers(of e: Element) -> [CALayer] {
        rustScrollSurface ? rustPage?.jumpLayers(e) ?? [] : []
    }
}

extension CAAnimation {
    static func fastFrames(screenRate: Int) -> LoomFrameRatePreference? {
        guard #available(macOS 12.0, *) else { return nil }
        return .fast(screenRate: Float(screenRate), lowPower: LoomFramePacing.lowPower)
    }

    func request(_ rate: LoomFrameRatePreference?) {
        if #available(macOS 12.0, *), let rate { preferredFrameRateRange = rate.range }
    }
}

extension ScrollLayer {
    static func flight(_ displacement: CGFloat, _ begin: Double, _ duration: Double, _ timing: LoomTiming?, _ screenRate: Int) -> CABasicAnimation {
        let a: CABasicAnimation
        if let timing {
            a = CABasicAnimation(keyPath: "position")
            a.timingFunction = LoomCurve.timingFunction(timing)
        } else {
            let omega = 9.23 / max(0.05, duration)
            let spring = CASpringAnimation("position", mass: 1, stiffness: omega * omega, damping: 2 * omega, seconds: duration)
            spring.initialVelocity = 0
            a = spring
        }
        (a.fromValue, a.toValue) = (NSValue(point: CGPoint(x: 0, y: displacement)), NSValue(point: .zero))
        (a.isAdditive, a.beginTime, a.duration) = (true, begin, duration)
        a.request(CAAnimation.fastFrames(screenRate: screenRate))
        return a
    }
}

final class LoomRustScrollBars {
    private struct Bar {
        weak var element: Element?
        let layer = ScrollLayer(), holder = CALayer()
        var last: ObjectIdentifier?, place = CGPoint.zero

        init(_ element: Element) {
            self.element = element
            holder.anchorPoint = .zero
            holder.masksToBounds = true
            holder.actions = ["position": NSNull(), "bounds": NSNull()]
            holder.addSublayer(layer.indicator)
        }

        var isShown: Bool { layer.indicator.opacity > 0 || layer.indicatorExpanded || layer.indicator.animation(forKey: "flash") != nil }
    }

    private unowned let page: LoomRustPage, view: LoomView
    private let root: CALayer
    private var bars: [Bar] = []

    init(_ page: LoomRustPage, in view: LoomView, over root: CALayer) { (self.page, self.view, self.root) = (page, view, root) }

    func bar(of element: Element) -> ScrollLayer? {
        guard element.kind == .scroll, element.style.scrollIndicators, page.isScrolling(element) else { return nil }
        if let known = bars.first(where: { $0.element === element }) { return known.layer }
        bars.append(Bar(element))
        update(bars.count - 1, element)
        attach(bars.count - 1, element)
        return bars.last?.layer
    }

    func show(afterStep: Bool) {
        for index in bars.indices.reversed() {
            guard bars[index].isShown, let element = bars[index].element, page.isScrolling(element) else {
                bars.remove(at: index).holder.removeFromSuperlayer()
                continue
            }
            update(index, element)
            if afterStep || bars[index].holder.superlayer == nil { attach(index, element) } else { move(index) }
        }
    }

    func leave() {
        for bar in bars { bar.holder.removeFromSuperlayer() }
        bars = []
    }

    private func update(_ index: Int, _ element: Element) {
        let layer = bars[index].layer
        layer.contentsScale = view.renderer.scale
        layer.showsIndicator = element.style.scrollIndicators
        layer.configure(element, theme: view.theme)
        layer.placeIndicator(knobs(of: element))
    }

    func knobs(of element: Element, at offset: CGFloat? = nil) -> (resting: ScrollLayer.Knob, expanded: ScrollLayer.Knob)? {
        let insets = element.styleScrollerInsets ?? (view.scrollerInsets.top, view.scrollerInsets.bottom)
        let geometry = [element.frame.width, element.frame.height, element.contentSize.height, offset ?? element.scrollOffset.y, max(1, view.renderer.scale),
                        insets.top, insets.bottom, element.contentInsetTop, element.contentInsetBottom]
        var reply = view.runtime.pageSession?.request([.string("barKnobs")] + geometry.map { .double(Double($0)) }, observing: true)
        guard let resting = reply?.rect(), let radius = reply?.double(), let expanded = reply?.rect(), let rounding = reply?.double() else { return nil }
        return ((resting, CGFloat(radius)), (expanded, CGFloat(rounding)))
    }

    private func attach(_ index: Int, _ element: Element) {
        let holder = bars[index].holder
        guard let frame = page.shownFrame(of: element), let last = page.lastLayer(of: element), let parent = last.superlayer else { return holder.removeFromSuperlayer() }
        if holder.superlayer !== parent || bars[index].last != ObjectIdentifier(last) {
            LoomLayerTransaction.begin(animated: false)
            parent.insertSublayer(holder, above: last)
            LoomLayerTransaction.commit()
            bars[index].last = ObjectIdentifier(last)
        }
        let place = parent.convert(frame, from: root), origin = parent.bounds.origin
        if holder.bounds.size != place.size { holder.bounds.size = place.size }
        bars[index].place = CGPoint(x: place.minX - origin.x, y: place.minY - origin.y)
        move(index)
    }

    private func move(_ index: Int) {
        let holder = bars[index].holder, place = bars[index].place
        guard let origin = holder.superlayer?.bounds.origin else { return }
        let position = CGPoint(x: origin.x + place.x, y: origin.y + place.y)
        if holder.position != position { holder.position = position }
    }
}
