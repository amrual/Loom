import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostFprintBusTests: XCTestCase {
    private let reader = "/net/reactivated/Fprint/Device/0"
    private var sent: [UInt32] = []
    private var statuses: [String] = []
    private var fails = false
    private func send(_ id: UInt32, _ member: String, _ device: String) -> Bool {
        sent.append(id)
        return !fails
    }
    private func observe(_ bus: HostFprintBus) -> PlatformObservation {
        bus.onStatus(device: reader) { [self] in statuses.append("\($0):\($1)") }
    }

    func testServiceLossNotifiesObserversAndRoutesStatusByDevice() {
        let bus = HostFprintBus(send: send), observation = observe(bus)
        var losses = 0
        let loss = bus.onServiceLoss { losses += 1 }
        defer { observation.cancel(); loss.cancel() }
        bus.receive(3, id: 0, code: 0, text: "\(reader)\nverify-retry-scan")
        bus.receive(3, id: 0, code: 1, text: "/net/reactivated/Fprint/Device/1\nverify-match")
        bus.receive(3, id: 0, code: 1, text: "missing-separator")
        bus.receive(4, id: 0, code: 0, text: "")
        XCTAssertEqual(losses, 1)
        XCTAssertEqual(statuses, ["verify-retry-scan:false"])
        bus.receive(3, id: 0, code: 1, text: "\(reader)\nverify-match")
        XCTAssertEqual(statuses, ["verify-retry-scan:false", "verify-match:true"])
    }

    func testServiceLossCancelsPendingCallsAndDecodesNewAnswers() {
        let bus = HostFprintBus(send: send), observation = observe(bus)
        var reconnectStarted: Bool?, found: String? = "initial", fingers: [String]?
        let loss = bus.onServiceLoss {
            bus.startVerification(device: self.reader) { reconnectStarted = $0 }
        }
        defer { observation.cancel(); loss.cancel() }
        bus.defaultDevice { found = $0 }
        bus.receive(4, id: 0, code: 0, text: "")
        bus.receive(2, id: sent[0], code: 1, text: reader)
        XCTAssertNil(found)
        bus.receive(2, id: sent[1], code: 1, text: "")
        XCTAssertEqual(reconnectStarted, true)
        bus.enrolledFingers(device: reader) { fingers = $0 }
        bus.receive(2, id: sent[2], code: 1, text: "left-thumb\nright-thumb")
        XCTAssertEqual(fingers, ["left-thumb", "right-thumb"])
        bus.enrolledFingers(device: reader) { fingers = $0 }
        bus.receive(2, id: sent[3], code: 1, text: "")
        XCTAssertEqual(fingers, [])
        bus.receive(3, id: 0, code: 1, text: "\(reader)\nverify-match")
        XCTAssertEqual(statuses, ["verify-match:true"])
    }

    func testFailedConnectLeavesCurrentNilAndConnectReusesExisting() throws {
        guard HostFprintBus.current == nil else { throw XCTSkip("HostFprintBus already connected") }
        XCTAssertNil(HostFprintBus.connect(open: { false }))
        XCTAssertNil(HostFprintBus.current)
        let bus = try XCTUnwrap(HostFprintBus.connect(open: { true }))
        defer { HostFprintBus.clearConnection(bus) }
        XCTAssertTrue(HostFprintBus.current === bus)
        var openCalls = 0
        XCTAssertTrue(HostFprintBus.connect(open: { openCalls += 1; return false }) === bus)
        XCTAssertEqual(openCalls, 0)
        bus.receive(4, id: 0, code: 0, text: "")
        XCTAssertTrue(HostFprintBus.current === bus)
    }

    func testLossDuringVerificationRefusesALateMatch() throws {
        for kind: UInt32 in [4, 5] {
            let bus = HostFprintBus(send: send)
            let verification = FprintUserVerification(bus: bus, deliver: { $0() })
            var results: [PlatformUserVerificationError] = []
            let token = verification.verify(.biometrics, reason: "check") {
                if case let .failure(error) = $0 { results.append(error) } else { XCTFail("accepted after loss") }
            }
            let find = try XCTUnwrap(sent.last)
            bus.receive(2, id: find, code: 1, text: reader)
            for _ in 0..<2 { bus.receive(2, id: try XCTUnwrap(sent.last), code: 1, text: "") }
            let start = try XCTUnwrap(sent.last)
            XCTAssertEqual(start, find + 2)
            bus.receive(kind, id: 0, code: 0, text: "")
            bus.receive(3, id: 0, code: 1, text: "\(reader)\nverify-match")
            XCTAssertEqual(results, [.unavailable])
            token.cancel()
        }
    }

    func testDisconnectClearsConnectionStateAndAllowsReconnect() throws {
        guard HostFprintBus.current == nil else { throw XCTSkip("HostFprintBus already connected") }
        let bus = try XCTUnwrap(HostFprintBus.connect(send: send, open: { true }))
        let observation = observe(bus)
        var losses = 0, opens = 0, started: [Bool] = []
        var next: HostFprintBus?, found: String? = "initial"
        let loss = bus.onServiceLoss { [self] in
            losses += 1
            if HostFprintBus.current == nil {
                next = HostFprintBus.connect(send: send, open: { opens += 1; return true })
            }
        }
        defer {
            observation.cancel()
            loss.cancel()
            HostFprintBus.clearConnection(bus)
            if let next { HostFprintBus.clearConnection(next) }
        }
        HostFprintBus().receive(5, id: 0, code: 0, text: "")
        XCTAssertTrue(HostFprintBus.current === bus)
        bus.receive(4, id: 0, code: 0, text: "")
        XCTAssertTrue(HostFprintBus.current === bus)
        XCTAssertEqual(losses, 1)
        XCTAssertNil(next)
        bus.defaultDevice { found = $0 }
        bus.startVerification(device: reader) { started.append($0) }
        bus.receive(5, id: 0, code: 0, text: "")
        bus.receive(2, id: sent[0], code: 1, text: reader)
        bus.receive(2, id: sent[1], code: 1, text: "")
        bus.receive(3, id: 0, code: 1, text: "\(reader)\nverify-match")
        bus.receive(5, id: 0, code: 0, text: "")
        XCTAssertNil(found)
        XCTAssertEqual(started, [false])
        XCTAssertEqual(statuses, [])
        XCTAssertEqual(losses, 2)
        XCTAssertEqual(opens, 1)
        let replacement = try XCTUnwrap(next)
        XCTAssertFalse(replacement === bus)
        let fresh = observe(replacement)
        defer { fresh.cancel() }
        bus.claim(device: reader) { XCTAssertFalse($0) }
        XCTAssertEqual(sent.count, 2)
        replacement.defaultDevice { found = $0 }
        replacement.startVerification(device: reader) { started.append($0) }
        XCTAssertEqual(Array(sent.prefix(2)), Array(sent.suffix(2)))
        HostFprintBus.route(bus.generation, 2, sent[0], 1, "old")
        HostFprintBus.route(bus.generation, 2, sent[1], 1, "")
        HostFprintBus.route(bus.generation, 3, 0, 1, "\(reader)\nverify-match")
        HostFprintBus.route(bus.generation, 5, 0, 0, "")
        XCTAssertTrue(HostFprintBus.current === replacement)
        XCTAssertEqual(started, [false])
        XCTAssertEqual(statuses, [])
        HostFprintBus.route(replacement.generation, 2, sent[2], 1, reader)
        HostFprintBus.route(replacement.generation, 2, sent[3], 1, "")
        HostFprintBus.route(replacement.generation, 3, 0, 1, "\(reader)\nverify-match")
        XCTAssertEqual(found, reader)
        XCTAssertEqual(started, [false, true])
        XCTAssertEqual(statuses, ["verify-match:true"])
    }
}
