import Foundation
import CLoomMacDisplay
import LoomCore
import LoomCoreAnimationCA

final class LoomRowPins {
    private weak var view: LoomMacPageView?
    weak var source: LoomMacPageView?
    var layers: [UInt64: CALayer] = [:]
    let changes = LoomPinLayers()
    private var heldOrigin: CGFloat?
    private var motionSerial = 0, placing = false, pending = false
    var releaseTrack: (layer: CALayer, key: String)?
    private var reducesMotion: Bool { LoomStandardLibrary.reduceMotionOverride ?? LoomMotionPreferences.reduceMotion }
    private(set) var rowSlide: (animation: CABasicAnimation, distance: CGFloat)? {
        didSet { releaseTrack = nil }
    }
    private(set) var transition: (duration: Double, timing: CAMediaTimingFunction)?

    init(view: LoomMacPageView) { self.view = view }

    func nextMotionKey() -> String { motionSerial &+= 1; return "loom.rowPin.move.\(motionSerial)" }

    func sourceChanged() {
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
        changes.source = id
        if let scroll = LoomPageScroll(page), var reply = page?.observe([.string("scrollInstance"), .null]), let instance = reply.count() {
            changes.presentation = .list([.int(instance), .double(scroll.scrollOffset.y), .bool(view?.window == nil || reducesMotion), rowSlide.map { .double($0.distance) } ?? .bool(false), .list([]), .list([])])
        } else {
            changes.presentation = .list([])
        }
        return changes
    }

    func hold() {
        guard !changes.holding else { return }
        transition = nil
        rowSlide = nil
        heldOrigin = LoomPageScroll(source?.rowSession?.handle)?.rowMotionOrigin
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
        guard let view else { return }
        placing = true
        view.refreshPins(self)
        placing = false
        if pending { pending = false; view.needsLayout = true }
    }

    func show(on display: LoomMacDisplay, rebind: Bool = true) {
        if rebind {
            let old = layers
            layers = changes.layers.compactMapValues { display.pinnedLayer(node: $0.node, ordinal: $0.ordinal) }
            for (id, layer) in old where layers[id] !== layer {
                if !layers.values.contains(layer) { display.placePin(layer, at: 0, fixed: true) }
            }
        }
        for (id, layer) in layers where rebind || changes.movements[id] != nil {
            guard let pin = changes.layers[id] else { continue }
            display.placePin(layer, at: pin.local, fixed: pin.fixed)
        }
        display.scrollPins(changes.offset)
        for (id, move) in changes.movements {
            guard changes.layers[id] != nil else { continue }
            if let layer = layers[id] { apply(move, to: layer) }
        }
        view?.placePinnedSlots(self)
        if transition != nil { finish() }
        changes.presented()
    }
}

struct LoomRowPinFollower { weak var view: (any LoomPageView)? }

extension LoomMacPageView {
    func notePinnedRowsRendered() { rowPinFollowers.forEach { $0.view?.rowPins?.place() } }
}

extension LoomPageView {
    var rowPins: LoomRowPins? { (self as? LoomMacPageView)?.pins }

    public func pinRows(to page: (any LoomPageView)?) {
        let source = page as? LoomMacPageView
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
