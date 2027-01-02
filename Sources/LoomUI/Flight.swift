import Foundation
import LoomApp; import LoomCore
import LoomCoreAnimationCA
import CLoomMacDisplay

final class LoomFlightLanding: LoomFlightLandingEntry {
    let record: LoomFlightRecord
    weak var page: LoomFlightPage?
    let host: LoomPresentationHost
    let identity: UInt64, standInEnd: Double

    @discardableResult init(_ record: LoomFlightRecord, in page: LoomFlightPage, overlay: LoomPresentationHost, identity: UInt64, hold: Double) {
        (self.record, self.page, self.identity) = (record, page, identity)
        standInEnd = record.standInEnd(since: CACurrentMediaTime(), hold: hold)
        host = LoomFlights.unclippedHost(frame: .zero)
        overlay.addSubview(host)
        LoomFlights.registry.add(self)
        DispatchQueue.main.asyncAfter(deadline: .now() + hold) { [weak self] in if let self { LoomFlights.land(self) } }
    }
}

protocol LoomFlightPage: AnyObject {
    var isLive: Bool { get }
    var display: LoomMacDisplay { get }
    var flightView: LoomPlatformView { get }
    var flightSession: LoomRustSession? { get }
    var flightImages: LoomImageSource? { get }
    func pagePoint(_ point: CGPoint) -> CGPoint
    func pageRect(_ rect: CGRect) -> CGRect
    func shownRect(_ rect: CGRect) -> CGRect
    func showRoutesAgain()
}

extension LoomFlightPage {
    func pagePoint(_ point: CGPoint) -> CGPoint { point }
    func pageRect(_ rect: CGRect) -> CGRect { rect }
    func shownRect(_ rect: CGRect) -> CGRect { rect }

    func catchFlights() -> Bool {
        guard !LoomFlights.pending.isEmpty, let window = flightView.window, let session = flightSession, session.document.hasFlightTargets else { return false }
        var caught = false
        for record in LoomFlights.pending where record.window === window {
            let result = record.deliver(to: session, since: LoomTraceClock.uptime(), visible: pageRect(flightView.visibleRect),
                                        rect: { pageRect(flightView.convert($0, from: nil)) }, point: { pagePoint(flightView.convert($0, from: nil)) })
            guard let result else { continue }
            if case .pending = result { continue }
            guard case let .landed(targets) = result, let overlay = LoomFlights.overlay(in: window) else {
                LoomFlights.drop(record, animated: result.isExpired)
                continue
            }
            LoomFlights.take(record)?.removeFromSuperlayer()
            for (id, hold) in targets { LoomFlightLanding(record, in: self, overlay: overlay, identity: id, hold: hold) }
            caught = true
            LoomFlights.notifyChanged()
        }
        return caught
    }

    func routeLandings(hosts: inout [(LoomPresentationHost, CGPoint)], routes: inout [UInt64]) -> [LoomFlightLanding] {
        var lifted: [LoomFlightLanding] = []
        for landing in LoomFlights.landings where landing.page === self {
            guard let overlay = landing.host.superview, flightView.window === landing.record.window,
                  var reply = flightSession?.handle?.observe([.string("flightRoute"), .int(Int(truncatingIfNeeded: landing.identity))]),
                  reply.integer(8) != nil, let frame = reply.rect() else { LoomFlights.land(landing); continue }
            let target = overlay.convert(flightView.convert(shownRect(frame), to: nil), from: nil)
            if landing.host.frame.isEmpty { lifted.append(landing) }
            if landing.host.frame != target { landing.host.frame = target }
            routes.append(landing.identity)
            hosts.append((landing.host, frame.origin))
        }
        return lifted
    }

    func coverLandings(_ targets: [LoomFlightLanding], on page: UInt64) {
        for group in Dictionary(grouping: targets, by: { $0.record.serial }).values {
            guard let landing = group.first, let image = landing.record.launch.snapshot,
                  var reply = flightSession?.handle?.observe([.string("flightCovers"), .list(group.map { .int(Int(truncatingIfNeeded: $0.identity)) })]) else { continue }
            while let id = reply.integer(8), let name = reply.text(), let node = reply.count(), let ordinal = reply.count(), let crop = reply.rect() {
                guard flightImages?.handles(name) == true, let target = group.first(where: { $0.identity == id }),
                      let layer = display.layers(page: page, node: UInt32(node), ordinal: UInt32(ordinal)).first else { continue }
                LoomFlightStandIns.show(image, crop: crop, on: layer, until: target.standInEnd)
            }
        }
    }
}

private final class MacFlightHost: LoomPageFlightHost {
    private weak var window: LoomHostWindow?

    init(_ window: LoomHostWindow) { self.window = window }

    func launch(_ launch: LoomFlightLaunch, known: [LoomFlightWeakElement], concealsElement: Element?) -> Bool {
        guard let window else { return false }
        let record = LoomFlights.registry.launch(launch, in: window, known: known)
        for case let page as LoomFlightPage in LoomRustSession.owners where page.isLive && page.flightView.window === window {
            if let session = page.flightSession, session.document.hasFlightTargets { record.rememberTargets(in: session) }
        }
        if launch.parks { record.parked = LoomFlights.park(launch, in: window) }
        if let source = launch.conceals?.appKitLayer { LoomLayerConceal.hide([source], key: LoomFlights.concealKey) }
        LoomFlights.notifyChanged()
        DispatchQueue.main.asyncAfter(deadline: .now() + launch.wait) { [weak record] in
            if let record, LoomFlights.pending.contains(where: { $0 === record }) { LoomFlights.drop(record, animated: true) }
        }
        return true
    }

    func cancelPending(_ id: String, animated: Bool) {
        for record in LoomFlights.pending where record.isFlight(id, in: window) { LoomFlights.drop(record, animated: animated) }
    }

    func cancel(_ id: String, animated: Bool) {
        cancelPending(id, animated: animated)
        for landing in LoomFlights.landings where landing.record.isFlight(id, in: window) { LoomFlights.land(landing) }
    }

    func isPending(_ id: String) -> Bool { LoomFlights.registry.isPending(id, in: window) }
    func isLanding(_ id: String) -> Bool { LoomFlights.registry.isLanding(id, in: window) }
}

extension LoomFlights {
    static var registry = LoomFlightRegistry<LoomFlightLanding>()
    static var pending: [LoomFlightRecord] { registry.pending }
    static var landings: [LoomFlightLanding] { registry.landings }
    static let concealKey = "loom.flight.conceal"

    static func defaultHost(_ window: LoomHostWindow) -> LoomFlightHost? { MacFlightHost(window) }

    static func ghost(named name: String) -> LoomPixelImage? { registry.snapshot(named: name) }

    static func reveal(_ record: LoomFlightRecord) {
        guard let source = registry.revealed(by: record)?.appKitLayer else { return }
        LoomLayerConceal.show([source], key: concealKey)
    }

    static func take(_ record: LoomFlightRecord) -> LoomHostLayer? {
        registry.take(record)
        defer { record.parked = nil }
        return record.parked
    }

    static func drop(_ record: LoomFlightRecord, animated: Bool) {
        if let parked = take(record) {
            if animated { fadeParked(parked, record.launch.drop) { releaseOverlay(record.window) } }
            else { parked.removeFromSuperlayer() }
        }
        reveal(record)
        releaseOverlay(record.window)
        notifyChanged()
    }

    static func land(_ landing: LoomFlightLanding) {
        guard registry.finish(landing) else { return }
        LoomLayerTransaction.still {
            landing.page?.showRoutesAgain()
            landing.host.removeFromSuperview()
            reveal(landing.record)
        }
        releaseOverlay(landing.record.window)
        notifyChanged()
    }
}
