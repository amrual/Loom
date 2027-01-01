import Foundation
import CLoomMacDisplay
import LoomCore
import LoomCoreAnimationCA

final class LoomRowPins: LoomViewPlugin {
    private weak var view: (any LoomPageView)?
    weak var source: (any LoomRowPinSource)?
    var layers: [UInt64: CALayer] = [:]
    let changes = LoomPinLayers()
    let follower = LoomGlideFollower(key: "loom.rowPin.glide")
    private var heldOrigin: CGFloat?
    private var motionSerial = 0, placing = false, pending = false
    var releaseTrack: (layer: CALayer, key: String)?
    private var reducesMotion: Bool { LoomStandardLibrary.reduceMotionOverride ?? LoomMotionPreferences.reduceMotion }
    private(set) var glide: LoomGlidePath?
    private(set) var rowSlide: (animation: CABasicAnimation, distance: CGFloat)? {
        didSet { releaseTrack = nil }
    }
    private(set) var transition: (duration: Double, timing: CAMediaTimingFunction)?

    init(view: any LoomPageView, source: (any LoomRowPinSource)? = nil) { self.view = view; self.source = source }

    var needs: LoomPluginNeeds { [.transforms, .hitMapping] }
    var blocksScrollFastPath: Bool { false }

    func didRender(_: LoomView) {}

    func detach(_ view: LoomView) { rowSlide = nil; follower.stopAll() }

    func shift(for element: Element) -> CGFloat? {
        guard let view = view as? LoomView, source != nil, element.style.hasRowPin else { return nil }
        return changes.layers.keys.first { view.runtime.projectedElement(instance: $0) === element }.flatMap(changes.shift)
    }

    func nextMotionKey() -> String { motionSerial &+= 1; return "loom.rowPin.move.\(motionSerial)" }

    func sourceChanged() {
        follower.stopAll()
        heldOrigin = nil
        rowSlide = nil
        transition = nil
        changes.holding = false
        changes.release = nil
        place()
    }

    func prepare() -> LoomPinLayers? {
        guard source != nil || changes.source != 0 else { return nil }
        let page = source?.rowSession?.handle, id = page?.id ?? 0
        let selected = changes.source == id ? changes.sourceScroll : nil
        changes.source = id
        glide = nil
        if let source = source as? LoomView, let place = source.rustPage?.pinScroll(selected), let scroll = place.element {
            glide = Self.flightPath(of: scroll, page: source.rustPage)
            changes.presentation = .list([.int(place.instance), .double(Double(scroll.scrollPosition)), .bool(view?.window == nil || reducesMotion || source.isGliding(scroll)),
                                         .bool(rowSlide != nil), .list((glide?.times ?? []).map(Value.double)),
                                         .list((glide?.offsets ?? []).map { .double(Double($0)) })])
        } else if source is LoomMacPageView, let scroll = LoomPageScroll(page), var reply = page?.observe([.string("scrollInstance"), .null]), let instance = reply.count() {
            changes.presentation = .list([.int(instance), .double(scroll.scrollOffset.y), .bool(view?.window == nil || reducesMotion), .bool(rowSlide != nil), .list([]), .list([])])
        } else {
            changes.presentation = .list([])
        }
        return changes
    }

    func hold() {
        guard !changes.holding else { return }
        transition = nil
        rowSlide = nil
        heldOrigin = (source as? LoomView).map { $0.rustPage?.pinScroll(changes.sourceScroll)?.element?.rowMotionOrigin } ?? LoomPageScroll(source?.rowSession?.handle)?.rowMotionOrigin
        place()
        changes.holding = true
    }

    func followRows(_ animation: CABasicAnimation, at origin: CGFloat) {
        if let heldOrigin { rowSlide = (animation, heldOrigin - origin) }
    }

    func release(duration: Double, timing: CAMediaTimingFunction) {
        guard changes.holding else { return }
        heldOrigin = nil
        changes.holding = false
        let animated = duration > 0 && view?.window != nil && !reducesMotion
        if animated {
            transition = (duration, timing)
            changes.release = (duration, .named("easeOut"))
        } else { rowSlide = nil }
        place()
    }

    func finish() {
        guard !changes.pendingRelease else { return }
        transition = nil
        guard changes.departing, let slide = rowSlide, let track = releaseTrack else {
            rowSlide = nil
            if changes.departing { place() }
            return
        }
        LoomFrameCommit.afterAnimations(on: track.layer, keys: [track.key]) { [weak self] in
            guard let self, self.rowSlide?.animation === slide.animation else { return }
            self.rowSlide = nil
            self.place()
        }
    }

    func place() {
        guard !placing else { pending = true; return }
        if let direct = view as? LoomMacPageView {
            placing = true
            direct.refreshPins(self)
            placing = false
            if pending { pending = false; direct.needsLayout = true }
            return
        }
        guard let page = (view as? LoomView)?.rustPage else { return }
        placing = true
        page.whenIdle { [weak self] in
            guard let self, let view = self.view as? LoomView else { return }
            defer { self.placing = false }
            for _ in 0..<2 {
                self.pending = false
                view.rustPage?.refreshPins(self)
                view.updateIfPending()
                if !self.pending { return }
            }
            DispatchQueue.main.async { [weak self] in self?.place() }
        }
    }

    func scrolled() {
        rowSlide = nil
        place()
    }

    func show(on display: LoomMacDisplay, rebind: Bool = true) {
        if rebind {
            let old = layers
            layers = changes.layers.compactMapValues { display.pinnedLayer(node: $0.node, ordinal: $0.ordinal) }
            for (id, layer) in old where layers[id] !== layer {
                follower.stop(layer)
                if !layers.values.contains(layer) { display.placePin(layer, at: 0, fixed: true) }
            }
        }
        if glide == nil, !follower.isEmpty { follower.stopAll() }
        for (id, layer) in layers where rebind || changes.movements[id] != nil {
            guard let pin = changes.layers[id] else { continue }
            display.placePin(layer, at: pin.local, fixed: pin.fixed)
        }
        display.scrollPins(changes.offset)
        for (id, move) in changes.movements {
            guard let shift = changes.shift(id) else { continue }
            if let layer = layers[id] { apply(move, to: layer, shift: shift) }
            (view as? LoomView)?.rustPage?.movePin(id, move, shift: shift, plugin: self)
        }
        (view as? LoomMacPageView)?.placePinnedSlots(self)
        if transition != nil { finish() }
        changes.presented()
    }
}

struct LoomRowPinFollower { weak var view: (any LoomPageView)? }

protocol LoomRowPinSource: LoomPageView { var rowPinFollowers: [LoomRowPinFollower] { get set } }

extension LoomRowPinSource {
    func notePinnedRowsRendered() { rowPinFollowers.forEach { $0.view?.rowPins?.place() } }
}

extension LoomView: LoomRowPinSource {}

extension LoomPageView {
    var rowPins: LoomRowPins? {
        if let view = self as? LoomView { return view.plugin(LoomRowPins.self) }
        return (self as? LoomMacPageView)?.pins
    }
    var rowPinSource: (any LoomRowPinSource)? { rowPins?.source }

    public func pinRows(to page: (any LoomPageView)?) {
        let source = page as? any LoomRowPinSource
        guard let rowPins, rowPins.source !== source else { return }
        rowPins.source?.rowPinFollowers.removeAll { $0.view == nil || $0.view === self }
        rowPins.source = source
        source?.rowPinFollowers.append(LoomRowPinFollower(view: self))
        rowPins.sourceChanged()
    }

    public func holdRowPins() { rowPins?.hold() }
    public func releaseRowPins(_ policy: LoomRowMotionPolicy?) { releaseRowPins(duration: policy?.duration ?? 0, timing: policy?.timing ?? CAMediaTimingFunction(name: .easeOut)) }
    public func releaseRowPins(duration: Double = 0, timing: CAMediaTimingFunction = CAMediaTimingFunction(name: .easeOut)) {
        rowPins?.release(duration: duration, timing: timing)
    }
}
