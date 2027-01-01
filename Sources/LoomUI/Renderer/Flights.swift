import CLoomHost
import Foundation
import LoomApp; import LoomBridge; import LoomCore
@_spi(LoomDesktop) import LoomUI

public final class FlightPicture {
    public let id: UInt32
    private let session = loom_image_session()

    init(_ id: UInt32) { self.id = id }

    init?(_ image: LoomPixelImage) {
        id = loom_image_create()
        guard id > 0, PicturePixels.show(image, as: id) else { return nil }
    }

    deinit { if session == loom_image_session() { loom_image_close(id) } }

    public static func taken(of e: Element, in screen: Screen, withPadding: Bool = true) -> FlightPicture? {
        guard screen.canCapture(e), screen.top.drawsRustPage, let page = screen.hostedPage, let handle = page.handle, let element = page.handles([e]).first?.id else { return nil }
        let picture = FlightPicture(loom_image_create()), layer = e.layerFrame, bounds = withPadding ? e.frame : layer
        guard picture.id > 0 else { return nil }
        loom_snapshot_begin()
        let drawn = loom_host_page_element_picture(handle, UInt64(truncatingIfNeeded: element), Float(layer.width), Float(layer.height), Float(screen.scale), Float(layer.minX - bounds.minX), Float(layer.minY - bounds.minY), true)
        return loom_snapshot_end(picture.id, 0, 0, Float(bounds.width), Float(bounds.height)) && drawn ? picture : nil
    }
}

public final class Flights {
    struct Mark: Equatable { let revision: Int, slide: CGPoint }

    private struct Source { weak var layer: LoomHostLayer? }

    private struct Summary: Equatable {
        var next = Double.infinity, flags: UInt8 = 0, pending: [UInt64] = [], landed: [UInt64] = [], pictures: [UInt64] = []

        init() {}

        init?(_ reply: inout LoomRustReader?) {
            guard let next = reply?.double(), let flags = reply?.byte(), let pending = reply?.items(minimum: 8, { $0.integer(8) }),
                  let landed = reply?.items(minimum: 8, { $0.integer(8) }), let pictures = reply?.items(minimum: 4, { $0.integer(4) }) else { return nil }
            (self.next, self.flags, self.pending, self.landed, self.pictures) = (next, flags, pending, landed, pictures)
        }
    }

    private let deck: LoomBridgeObject
    private var summary = Summary(), revision = 0, pages: Set<UInt64> = []
    private var hidden: [UInt64: Source] = [:], captures: [UInt64: () -> FlightPicture?] = [:]
    private(set) var held: [UInt64: FlightPicture] = [:]

    init() {
        guard let deck = LoomBridgeObject.open("flightDeck") else { preconditionFailure("the library keeps no flights") }
        self.deck = deck
    }

    var isIdle: Bool { summary.next == .infinity }
    var next: Double? { isIdle ? nil : summary.next }
    func isPending(_ id: String) -> Bool { ask("pending", .string(id))?.firstFlag == true }
    func isLanding(_ id: String) -> Bool { ask("landing", .string(id))?.firstFlag == true }

    private func ask(_ question: String, _ about: Value) -> LoomRustReader? { isIdle ? nil : deck.observe([.string(question), about]) }

    private func follow(_ reply: LoomRustReader?) {
        var reply = reply
        guard let next = Summary(&reply), next != summary else { return }
        let last = summary, ended = Set(last.pending + last.landed).subtracting(next.pending + next.landed)
        (summary, revision) = (next, revision &+ 1)
        if isIdle { pages = [] }
        held = held.filter { next.pictures.contains($0.key) }
        captures = captures.filter { next.pending.contains($0.key) }
        for serial in ended {
            if let layer = hidden.removeValue(forKey: serial)?.layer, !hidden.values.contains(where: { $0.layer === layer }) { layer.isHidden = false }
        }
        if (last.pending, last.landed) != (next.pending, next.landed) { LoomFlights.notifyChanged() }
        if !ended.isEmpty { requestHostFrame(170) }
    }

    @discardableResult
    func launch(_ launch: LoomFlightLaunch, picture: FlightPicture?, capture: Element? = nil, conceals source: Element?, from screen: Screen, past others: [LoomRustSession] = []) -> Bool {
        let targets = (screen.top.documents.filter(\.document.hasFlightTargets).compactMap(\.runtime.pageSession) + others).compactMap(\.handle)
        let concealed = source.flatMap { screen.hostedPage?.handles([$0]).first?.id }, page = screen.hostedPage?.handle, look = launch.drop
        let anchors: [Value] = launch.anchors.map { .list([.string($0), .double($1.x), .double($1.y)]) }
        let drop: [Value] = [.double(look.scale), .double(look.duration), .double(look.fadeDuration), .bool(look.spring)]
        var hides = Value.null
        if let page, let concealed { hides = .list([.id(page), .int(concealed)]) }
        let about: [Value] = [.string(launch.id), .box(launch.frame), .double(launch.cornerRadius), launch.snapshotFrame.map(Value.box) ?? .null, .list(anchors)]
        let rest: [Value] = [.bool(launch.parks), .double(launch.timeout), .list(drop), picture.map { .int(Int($0.id)) } ?? .null, hides, .list(targets.map(\.value))]
        var reply = deck.tell([.string("launch"), .double(screen.top.clock.now)] + about + rest)
        guard let serial = reply?.integer(8) else { return false }
        launch.conceals?.isHidden = true
        hidden[serial] = launch.conceals.map(Source.init)
        if let picture { held[UInt64(picture.id)] = picture }
        if picture == nil, let capture {
            captures[serial] = { [weak screen, weak capture] in
                guard let screen, let capture, screen.isInWindow, screen.isShown(capture) else { return nil }
                return FlightPicture.taken(of: capture, in: screen)
            }
        }
        if concealed != nil, let page { pages.insert(page) }
        follow(reply)
        if source != nil && !screen.top.drawing { _ = screen.hostedPage?.conceal(in: screen, flights: self, onLaunch: true) }
        RenderWindows.holding(screen.top).perform {
            screen.top.askAgain()
            requestHostFrame(169)
        }
        return true
    }

    func cancelPending(_ id: String, at time: Double?) { follow(deck.tell([.string("cancel"), .string(id), .bool(false), time.map(Value.double) ?? .null])) }
    func cancel(_ id: String, animated: Bool, at time: Double) { follow(deck.tell([.string("cancel"), .string(id), .bool(true), animated ? .double(time) : .null])) }
    public func end() { follow(deck.tell([.string("end")])) }

    func step(at time: Double, in window: Screen) {
        guard summary.next <= time else { return }
        let shown = window.documents.filter(\.document.hasFlightTargets).compactMap { screen in screen.runtime.pageSession?.handle.map { (screen, $0) } }
        var reply = deck.tell([.string("step"), .double(time), .list(shown.map(\.1.value))])
        let looks = reply?.byte() == 1
        follow(reply)
        if looks { for (screen, page) in shown { judge(page.observe([.string("standIns"), deck.value, .double(time)]), on: screen, page, at: time) } }
    }

    func update(_ screen: Screen) -> Bool {
        guard screen.document.hasFlightTargets, let session = screen.runtime.pageSession, let page = session.handle, !summary.pending.isEmpty || pages.contains(page.id) else { return false }
        let now = screen.clock.advanced, place = screen.restingPlacement, seen = screen.restingRect
        guard !seen.isEmpty else { return false }
        var changes = true, landed: [UInt64] = [], photos: LoomRustReader?
        _ = session.accept([.string("catch"), deck.value, .double(now), .double(screen.clock.mediaOffset + now),
                            .list([place.a, place.b, place.c, place.d, place.tx, place.ty].map(Value.double)), .box(seen)], reply: { reply in
            changes = reply.byte() != 0
            landed = reply.items(minimum: 8) { $0.integer(8) } ?? []
            photos = reply
        })
        if changes { follow(deck.observe([.string("summary")])) }
        guard !landed.isEmpty else { return false }
        pages.insert(page.id)
        for element in landed.compactMap(session.projectedElement(instance:)) {
            screen.painter.rowMoves.cancelEntrance(of: element)
            screen.cancelHostedRowEntrance(of: element)
        }
        judge(photos, on: screen, page, at: now)
        return true
    }

    private func judge(_ photos: LoomRustReader?, on screen: Screen, _ page: LoomBridgeObject, at time: Double) {
        var photos = photos, states: [Value] = []
        while let id = photos?.integer(8), let name = photos?.text(), let size = photos?.size() {
            states.append(.list([.id(id), .int(screen.images.standIn(for: name, size))]))
        }
        follow(states.isEmpty ? deck.observe([.string("summary")]) : page.observe([.string("standIns"), deck.value, .double(time), .list(states)]))
    }

    func mark(of screen: Screen, _ page: UInt64) -> Mark? { isIdle || !pages.contains(page) ? nil : Mark(revision: revision, slide: summary.landed.isEmpty ? .zero : screen.totalSlide) }
    func placing(_ mark: Mark, at time: Double) -> [Value] { [deck.value, .double(mark.slide.x), .double(mark.slide.y), .double(time)] }
    var fades: Bool { summary.flags & 1 != 0 }

    func airborne(in screen: Screen) -> [Element] { screen.hostedPage?.airborne.compactMap(screen.runtime.projectedElement(instance:)) ?? [] }

    func picture(named name: String) -> HostPicture? {
        guard name.hasPrefix(LoomFlightRecord.ghostPrefix), var reply = ask("picture", .string(name)), let id = reply.integer(4), held[id] != nil else { return nil }
        return HostPicture(id: UInt32(id))
    }

    func placeStills(on canvas: Canvas, in window: Screen) {
        for (serial, capture) in captures {
            captures[serial] = nil
            guard let picture = capture() else { continue }
            held[UInt64(picture.id)] = picture
            follow(deck.tell([.string("picture"), .int(Int(serial)), .int(Int(picture.id))]))
        }
        var parked = summary.flags & 2 != 0 ? ask("parked", .double(window.painter.time)) : nil
        while let id = parked?.integer(4), let r = parked?.rect(), let radius = parked?.double(), let scale = parked?.double(), let duration = parked?.double(),
              let fade = parked?.double(), let elapsed = parked?.double(), let spring = parked?.byte(), let dropping = parked?.byte() {
            var pose = LoomImagePose(scale: scale, duration: duration, fade: fade, elapsed: elapsed, spring: spring != 0, dropping: dropping != 0)
            let frame = canvas.t.bounds(r), radius = Float(radius * canvas.t.magnitude)
            let x = Float(frame.minX), y = Float(frame.minY), w = Float(frame.width), h = Float(frame.height)
            _ = loom_image_paint(UInt32(id), 0, x, y, w, h, x, y, w, h, radius, radius, radius, radius,
                                 0, Float(canvas.alpha), Float(max(1, 1 / canvas.t.magnitude)), &pose)
        }
        if fades { window.painter.again(1.0 / 60) }
    }
}

private extension LoomBridgeObject {
    var value: Value { .id(id) }
}

private extension Value {
    static func id(_ id: UInt64) -> Value { .int(Int(truncatingIfNeeded: id)) }
    static func box(_ r: CGRect) -> Value { .list([.double(r.minX), .double(r.minY), .double(r.width), .double(r.height)]) }
}

extension Images {
    func standIn(for name: String, _ size: CGSize) -> Int {
        guard !name.isEmpty else { return 0 }
        if let id = host?(name, size)?.id ?? picture(name) { return loom_image_visible(id) ? 2 : 1 }
        return art(name) == nil ? 1 : 0
    }
}

extension Screen {
    var documents: [Screen] { [self] + shownDocuments.values.flatMap(\.documents) }

    var visibleRect: CGRect {
        let own = CGRect(origin: .zero, size: size)
        guard let (parent, host) = hosting else { return own }
        let shown = LoomElementReach(host, in: parent.visibleRect) { parent.window($0).bounds(CGRect(origin: .zero, size: $0.frame.size)) }.visibleFrame
        guard !shown.isNull, let back = placement.inverse else { return .null }
        return own.intersection(back.bounds(parent.placement.bounds(shown)))
    }

    var totalSlide: CGPoint {
        sequence(first: self, next: \.parent).reduce(into: CGPoint.zero) { $0 = CGPoint(x: $0.x + $1.slid.x, y: $0.y + $1.slid.y) }
    }

    fileprivate var restingPlacement: Affine {
        let slide = totalSlide
        return slide == .zero ? placement : placement.then(.translation(-Double(slide.x), -Double(slide.y)))
    }

    fileprivate var restingRect: CGRect {
        guard totalSlide != .zero, let back = restingPlacement.inverse else { return visibleRect }
        return CGRect(origin: .zero, size: size).intersection(back.bounds(CGRect(origin: .zero, size: top.size)))
    }

    func canCapture(_ e: Element) -> Bool { !protects(around: e, subtree: true) && shownDocuments.values.allSatisfy { $0.canCapture($0.runtime.root) } }

    func wakeForPicture() {
        for screen in documents where screen.drawsRustPage && screen.hostedPage?.hasLeavingViews != true { screen.wakeHostedPage() }
    }

    func captureAllowed(_ e: Element, subtree: Bool) -> Bool? {
        guard permitsCapture, !e.style.preventsCapture, !runtime.hasPendingChanges else { return nil }
        return (runtime.pageSession ?? session.engine.hostedSession)?.handle?.observe([.string("captureAllowed"), .string(e.style.id), .bool(subtree)])?.firstFlag
    }

    func protects(around e: Element, subtree: Bool = false, upTo stage: Screen? = nil) -> Bool {
        captureAllowed(e, subtree: subtree) != true || hosting.map { $0.parent !== stage && $0.parent.protects(around: $0.element, upTo: stage) } == true
    }

    func leavingOutProtected<T>(_ draw: () -> T) -> T {
        let painters = documents.map(\.painter)
        painters.forEach { $0.leavesOutProtected = true }
        defer { painters.forEach { $0.leavesOutProtected = false } }
        return draw()
    }

    func isFlightPending(_ id: String) -> Bool { top.flights?.isPending(id) == true }
    func isFlightLanding(_ id: String) -> Bool { top.flights?.isLanding(id) == true }
    func cancelFlight(_ id: String, animated: Bool) { top.flights?.cancel(id, animated: animated, at: clock.now) }

    @discardableResult
    public func launchFlight(_ id: String, snapshotFrame: CGRect? = nil, anchors: [String: CGPoint] = [:], parks: Bool = false, timeout: Double = 1,
                      drop: LoomFlightDrop = .fade, conceals: Bool = false) -> Bool {
        guard isInWindow, let (source, local) = runtime.pageSession?.flightPart("flightSource", .string(id), in: runtime.root) else { return false }
        cancelFlight(id, animated: false)
        guard !reducesMotion else { return false }
        let launch = LoomFlightLaunch(id: id, frame: placement.bounds(local), cornerRadius: source.style.cornerRadius, snapshotFrame: snapshotFrame.map(placement.bounds),
                                      anchors: anchors.mapValues(placement.apply), parks: parks, timeout: timeout, drop: drop)
        guard launch.isVisible else { return false }
        return top.openFlights().launch(launch, picture: .taken(of: source, in: self), capture: source, conceals: conceals ? source : nil, from: self)
    }

}
