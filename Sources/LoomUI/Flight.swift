import Foundation
import LoomApp; import LoomCore
import LoomCoreAnimationCA
import CLoomMacDisplay
import LoomBridge

final class LoomFlightRecord {
    weak var window: LoomHostWindow?
    let serial: Int
    let launch: LoomFlightLaunch
    let ghost: String
    var parked: LoomHostLayer?

    init(_ launch: LoomFlightLaunch, window: LoomHostWindow, serial: Int, ghost: String) {
        self.window = window
        self.serial = serial
        self.launch = launch
        self.ghost = ghost
    }
}

final class LoomFlightLanding {
    let record: LoomFlightRecord
    weak var page: LoomMacPageView?
    let host: LoomPresentationHost
    let identity: UInt64, standInEnd: Double

    @discardableResult init(_ record: LoomFlightRecord, in page: LoomMacPageView, overlay: LoomPresentationHost, identity: UInt64, hold: Double, covering: Double) {
        (self.record, self.page, self.identity) = (record, page, identity)
        standInEnd = CACurrentMediaTime() + covering
        host = LoomFlights.unclippedHost(frame: .zero)
        overlay.addSubview(host)
        LoomFlights.landings.append(self)
        DispatchQueue.main.asyncAfter(deadline: .now() + hold) { [weak self] in if let self { LoomFlights.land(self) } }
    }
}

extension LoomMacPageView {
    func catchFlights() -> Bool {
        guard !LoomFlights.pending.isEmpty, let window, session.document.hasFlightTargets,
              let deck = LoomFlights.registry else { return false }
        var caught = false
        let box = LoomDocumentModal.rectValue
        let key = Value.int(Int(bitPattern: ObjectIdentifier(window)))
        for record in LoomFlights.pending where record.window === window {
            let launch = record.launch
            let anchors: [Value] = launch.anchors.map { key, point in
                let local = convert(point, from: nil)
                return .list([.string(key), .double(local.x), .double(local.y)])
            }
            let source = convert(launch.frame, from: nil)
            let snapshot = launch.snapshotFrame.map { convert($0, from: nil) } ?? source
            _ = session.accept([.string("flight"), .int(Int(deck.id)), key, .int(record.serial), .double(LoomTraceClock.uptime()),
                                box(source), box(snapshot), .list(anchors), box(visibleRect)], reply: { reply in
                guard let status = reply.byte(), status != 0, LoomFlights.pending.contains(where: { $0 === record }) else { return }
                guard status == 3, let count = reply.count(), let overlay = LoomFlights.overlay(in: window) else {
                    LoomFlights.drop(record, animated: status == 2)
                    return
                }
                LoomFlights.take(record)?.removeFromSuperlayer()
                for _ in 0..<count {
                    guard let id = reply.integer(8), let hold = reply.double(), let covering = reply.double() else { return }
                    LoomFlightLanding(record, in: self, overlay: overlay, identity: id, hold: hold, covering: covering)
                }
                caught = true
                LoomFlights.notifyChanged()
            })
        }
        return caught
    }

    func routeLandings(hosts: inout [(LoomPresentationHost, CGPoint)], routes: inout [UInt64]) -> [LoomFlightLanding] {
        var lifted: [LoomFlightLanding] = []
        for landing in LoomFlights.landings where landing.page === self {
            guard let overlay = landing.host.superview, window === landing.record.window,
                  var reply = session.handle?.observe([.string("flightRoute"), .int(Int(truncatingIfNeeded: landing.identity)), .string("mount")]),
                  let frame = reply.rect(), reply.integer(8) == landing.identity else { LoomFlights.land(landing); continue }
            let target = overlay.convert(convert(frame, to: nil), from: nil)
            if landing.host.frame.isEmpty { lifted.append(landing) }
            if landing.host.frame != target { landing.host.frame = target }
            routes.append(landing.identity)
            hosts.append((landing.host, frame.origin))
        }
        return lifted
    }

    func coverLandings(_ targets: [LoomFlightLanding], on page: UInt64) {
        for landing in targets {
            for root in landing.host.layer?.sublayers ?? [] {
                LoomRowMotion.cancelEntrance(on: root.sublayers ?? [])
            }
        }
        guard targets.contains(where: { $0.record.launch.snapshot != nil }),
              var reply = session.handle?.observe([.string("flightCovers"),
                  .list(targets.map { .int(Int(truncatingIfNeeded: $0.identity)) }),
                  .list(targets.map { $0.record.launch.snapshot == nil ? .null : .int($0.record.serial) })]) else { return }
        while let index = reply.count(), targets.indices.contains(index), let name = reply.text(), let instance = reply.count(), let crop = reply.rect() {
            let target = targets[index]
            guard let image = target.record.launch.snapshot, flightImages?.handles(name) == true,
                  let layer = display.layers(page: page, node: .max - 2, ordinal: UInt32(instance)).first else { continue }
            LoomFlightStandIns.show(image, crop: crop, on: layer, until: target.standInEnd)
        }
    }
}

private final class MacFlightHost: LoomPageFlightHost {
    private weak var window: LoomHostWindow?
    private let key: Value

    init(_ window: LoomHostWindow) {
        self.window = window
        key = .int(Int(bitPattern: ObjectIdentifier(window)))
    }

    func launch(_ launch: LoomFlightLaunch, known: [LoomFlightWeakElement], concealsElement: Element?) -> Bool {
        guard let window else { return false }
        var pages: [Value] = []
        for case let page as LoomMacPageView in LoomRustSession.owners where page.isLive && page.window === window {
            if page.session.document.hasFlightTargets, let handle = page.session.handle { pages.append(.int(Int(handle.id))) }
        }
        let parked = launch.parks ? LoomFlights.park(launch, in: window) : nil
        let source = launch.conceals.map { Value.int(Int(bitPattern: ObjectIdentifier($0))) } ?? .null
        guard var reply = LoomFlights.registry?.tell([.string("launch"), .double(LoomTraceClock.uptime()), key, .string(launch.id),
              LoomDocumentModal.rectValue(launch.frame), .double(launch.cornerRadius), .double(launch.timeout),
              .bool(launch.snapshot != nil), .bool(parked != nil), source, .list(pages)]),
              let serial = reply.integer(8), let wait = reply.double(), let ghost = reply.text() else {
            parked?.removeFromSuperlayer()
            LoomFlights.releaseOverlay(window)
            return false
        }
        let record = LoomFlightRecord(launch, window: window, serial: Int(serial), ghost: ghost)
        record.parked = parked
        LoomFlights.pending.append(record)
        if let source = launch.conceals?.appKitLayer { LoomLayerConceal.hide([source], key: LoomFlights.concealKey) }
        LoomFlights.notifyChanged()
        DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [weak record] in
            if let record, LoomFlights.pending.contains(where: { $0 === record }) { LoomFlights.drop(record, animated: true) }
        }
        return true
    }

    func cancelPending(_ id: String, animated: Bool) {
        for record in LoomFlights.pending where record.window === window && record.launch.id == id { LoomFlights.drop(record, animated: animated) }
    }

    func cancel(_ id: String, animated: Bool) {
        cancelPending(id, animated: animated)
        for landing in LoomFlights.landings where landing.record.window === window && landing.record.launch.id == id { LoomFlights.land(landing) }
    }

    func isPending(_ id: String) -> Bool { !LoomFlights.pending.isEmpty && LoomFlights.registry?.observe([.string("pending"), key, .string(id)])?.firstFlag == true }
    func isLanding(_ id: String) -> Bool { !LoomFlights.landings.isEmpty && LoomFlights.registry?.observe([.string("landing"), key, .string(id)])?.firstFlag == true }
}

extension LoomFlights {
    static let registry = LoomBridgeObject.open("flightDeck")
    static var pending: [LoomFlightRecord] = []
    static var landings: [LoomFlightLanding] = []
    static let concealKey = "loom.flight.conceal"

    static func defaultHost(_ window: LoomHostWindow) -> LoomFlightHost? { MacFlightHost(window) }

    static func ghost(named name: String) -> LoomPixelImage? {
        if let record = pending.first(where: { $0.ghost == name }) { return record.launch.snapshot }
        if let landing = landings.first(where: { $0.record.ghost == name }) { return landing.record.launch.snapshot }
        guard !pending.isEmpty || !landings.isEmpty,
              var reply = registry?.observe([.string("picture"), .string("window"), .string(name)]), let id = reply.integer(8) else { return nil }
        return pending.first { $0.serial == id }?.launch.snapshot ?? landings.first { $0.record.serial == id }?.record.launch.snapshot
    }

    static func reveal(_ record: LoomFlightRecord, target: Value = .null) {
        guard registry?.tell([.string("cancel"), .int(record.serial), target])?.firstFlag == true,
              let source = record.launch.conceals?.appKitLayer else { return }
        LoomLayerConceal.show([source], key: concealKey)
    }

    static func take(_ record: LoomFlightRecord) -> LoomHostLayer? {
        pending.removeAll { $0 === record }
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
        guard let index = landings.firstIndex(where: { $0 === landing }) else { return }
        landings.remove(at: index)
        LoomLayerTransaction.still {
            landing.page?.showRoutesAgain()
            landing.host.removeFromSuperview()
            reveal(landing.record, target: .int(Int(truncatingIfNeeded: landing.identity)))
        }
        releaseOverlay(landing.record.window)
        notifyChanged()
    }
}
