import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostMainQueueTests: XCTestCase {
    private let wake = HostMainQueue.wake
    private var kept: [Any] = []

    override func tearDown() { HostMainQueue.wake = wake }

    func testTheWindowWakesAfterTheWorkWasQueued() {
        var order: [String] = []
        let woken = expectation(description: "woken")
        HostMainQueue.wake = {
            DispatchQueue.main.async {
                order.append("woken")
                woken.fulfill()
            }
        }
        DispatchQueue.global().async { HostMainQueue.async { order.append("work") } }
        wait(for: [woken], timeout: 5)
        XCTAssertEqual(order, ["work", "woken"])
    }

    func testAnswersOfThePortalAndOfNotificationsWakeTheWindow() {
        let disconnected = HostPortalBus(connected: false)
        let appearance = HostAppearance()
        let platform = LinuxPlatform(portal: disconnected, notifications: HostNotifications(connection: 0, state: .unavailable), monitors: nil, idle: LinuxPlatform.systemIdleTime(), appearance: appearance)
        assertWakes("file panel") { kept.append(platform.filePanels.open(PlatformOpenPanelRequest(), host: .modal) { _ in }) }
        assertWakes("location") { kept.append(platform.location.requestFix(accuracy: .street) { _ in }) }
        assertWakes("camera") { platform.capturePermissions.request(.video) { _ in } }
        assertWakes("known permission") { platform.capturePermissions.request(.audio) { _ in } }
        kept.append(platform.application.observeAppearance {})
        assertWakes("appearance") { appearance.receive(LoomAppearance(), look: true, display: false) }
        assertWakes("notifications") { platform.notifications.requestAuthorization { _ in } }
    }

    func testTheTrayAndMediaKeysWakeTheWindow() {
        let tray = HostStatusItem(deliver: HostMainQueue.async), player = HostMediaControls(deliver: HostMainQueue.async)
        assertWakes("tray click") { tray.receive(2) }
        assertWakes("tray menu") { tray.receive(4, name: "open") }
        assertWakes("media key") { player.receive(LoomPlayerEvent(kind: .nextTrack, connection: 0, seconds: 0)) }
        assertWakes("media seek") { player.receive(LoomPlayerEvent(kind: .seek, connection: 0, seconds: 12)) }
    }

    func testPendingPortalRepliesAreAnsweredWhenBusDisconnects() {
        final class Collector: @unchecked Sendable {
            private let lock = NSLock()
            var values: [String] = []
            func append(_ value: String) { lock.withLock { values.append(value) } }
        }
        var sent: [UInt32] = []
        let bus = HostPortalBus(connected: true) { sent.append($0) }
        let filePanels = HostFilePanels.make(bus: bus, deliver: { $0() }, cancel: { _ in })
        let location = HostLocation(bus: bus, deliver: { $0() }, cancel: { _ in })
        let camera = HostCapturePermissions(bus: bus, deliver: { $0() })
        let answers = Collector()
        kept.append(filePanels.open(PlatformOpenPanelRequest(), host: .modal) {
            if case .failed = $0 { answers.append("chooser:failed") } else { answers.append("chooser:other") }
        })
        kept.append(location.requestFix(accuracy: .street) {
            answers.append($0 == .failure(.unavailable) ? "loc:unavailable" : "loc:other")
        })
        camera.request(.video) { answers.append($0 ? "cam:ok" : "cam:nil") }
        bus.availableSourceTypes { answers.append($0 == nil ? "cast:nil" : "cast:ok") }

        XCTAssertEqual(sent.count, 4)
        XCTAssertEqual(bus.pendingReplyCount, 4)
        XCTAssertTrue(answers.values.isEmpty)

        var wakes = 0
        HostMainQueue.wake = { wakes += 1 }
        var lost = LoomPortalEvent()
        lost.kind = .lost
        bus.receive(lost)

        XCTAssertEqual(bus.pendingReplyCount, 0)
        XCTAssertEqual(answers.values.sorted(), [
            "cam:nil", "cast:nil", "chooser:failed",
            "loc:unavailable",
        ])
        XCTAssertEqual(camera.status(of: .video), .undetermined)
        XCTAssertGreaterThan(wakes, 0)

        var lateCamera = true
        camera.request(.video) { lateCamera = $0 }
        XCTAssertFalse(lateCamera)
        var lateAnswered = false
        kept.append(bus.watchNetwork {
            XCTAssertNil($0)
            lateAnswered = true
        })
        XCTAssertTrue(lateAnswered)
        XCTAssertEqual(sent.count, 4)
        XCTAssertEqual(bus.pendingReplyCount, 0)
    }

    func testHostFilePanelsMapsRepliesCancellationAndFilters() throws {
        var sent: [UInt32] = []
        var cancelled: [UInt32] = []
        let bus = HostPortalBus(connected: true) { sent.append($0) }
        let panels = HostFilePanels.make(bus: bus, deliver: { $0() }, cancel: { cancelled.append($0) })
        var results: [String] = []

        func describe<T>(_ result: PlatformPanelResult<T>) -> String {
            switch result {
            case .chosen: "chosen"
            case .cancelled: "cancelled"
            case .failed: "failed"
            }
        }

        for (code, expected): (UInt32, String) in [(1, "cancelled"), (.max, "failed"), (0, "failed")] {
            _ = panels.open(PlatformOpenPanelRequest(), host: .modal) { results.append(describe($0)) }
            var reply = LoomPortalEvent()
            reply.kind = .replied
            reply.id = try XCTUnwrap(sent.last)
            reply.code = code
            bus.receive(reply)
            XCTAssertEqual(results.last, expected)
        }

        results = []
        let savePanel = panels.save(PlatformSavePanelRequest(nameFieldStringValue: "a.txt"), host: .modal) { results.append(describe($0)) }
        let saveID = try XCTUnwrap(sent.last)
        savePanel.cancel()
        XCTAssertEqual(results, ["cancelled"])
        XCTAssertEqual(cancelled, [saveID])
        XCTAssertEqual(bus.pendingReplyCount, 0)

        final class ParentWindow: PortalParentWindow {
            let portalIdentifier = "x11:2b"
            var onClose: (() -> Void)?
            func observeClose(_ handler: @escaping () -> Void) -> PlatformObservation {
                onClose = handler
                return PlatformBlockObservation { [weak self] in self?.onClose = nil }
            }
        }
        let window = ParentWindow()
        results = []
        _ = panels.open(PlatformOpenPanelRequest(), host: .sheet(window: window)) { results.append(describe($0)) }
        let sheetID = try XCTUnwrap(sent.last)
        window.onClose?()
        XCTAssertEqual(results, ["cancelled"])
        XCTAssertEqual(cancelled, [saveID, sheetID])
        XCTAssertNil(window.onClose)

        XCTAssertEqual(HostFilePanels.encodeFilters(directory: true, extensions: ["png"], contentTypes: nil), "")
        XCTAssertEqual(HostFilePanels.encodeFilters(directory: false, extensions: ["png", "bad\next", "a\0b", "jpg"], contentTypes: ["public.image"]), "e:png\ne:jpg")
        XCTAssertEqual(HostFilePanels.encodeFilters(directory: false, extensions: [], contentTypes: ["public.image"]), "")
        XCTAssertEqual(HostFilePanels.encodeFilters(directory: false, extensions: nil, contentTypes: ["public.image", "public.movie"]), "t:public.image\nt:public.movie")
        XCTAssertEqual(HostFilePanels.encodeFilters(directory: false, extensions: nil, contentTypes: ["public.image", "bad\nkind"]), "t:public.image\nt:invalid")
    }

    func testHostLocationMapsRepliesAndCancellation() throws {
        var sent: [UInt32] = []
        var cancelled: [UInt32] = []
        let bus = HostPortalBus(connected: true) { sent.append($0) }
        let location = HostLocation(bus: bus, deliver: { $0() }, cancel: { cancelled.append($0) })
        var received: [Result<PlatformLocationFix, PlatformLocationError>] = []

        let okToken = location.requestFix(accuracy: .neighborhood) { received.append($0) }
        let okID = try XCTUnwrap(sent.last)
        var okEvent = LoomPortalEvent()
        okEvent.kind = .replied
        okEvent.id = okID
        okEvent.code = 0
        okEvent.place = LoomLocation(
            latitude: 50.45, longitude: 30.52, accuracy: 25,
            altitude: LoomReading(value: 120, known: true),
            speed: LoomReading(value: 1.5, known: true),
            heading: LoomReading(value: 90, known: true),
            seconds: 1_000, microseconds: 500_000, dated: true
        )
        bus.receive(okEvent)
        okToken.cancel()
        let expectedFix = try XCTUnwrap(PlatformLocationFix(
            latitude: 50.45, longitude: 30.52, accuracy: 25, altitude: 120, course: 90, speed: 1.5, date: Date(timeIntervalSince1970: 1_000.5)
        ))
        XCTAssertEqual(received, [.success(expectedFix)])
        XCTAssertEqual(cancelled, [])

        for (code, error): (UInt32, PlatformLocationError) in [(1, .denied), (2, .disabled), (.max, .unavailable)] {
            received = []
            let token = location.requestFix(accuracy: .street) { received.append($0) }
            var reply = LoomPortalEvent()
            reply.kind = .replied
            reply.id = try XCTUnwrap(sent.last)
            reply.code = code
            bus.receive(reply)
            withExtendedLifetime(token) {}
            XCTAssertEqual(received, [.failure(error)])
        }

        received = []
        let inFlight = location.requestFix(accuracy: .street) { received.append($0) }
        let cancelID = try XCTUnwrap(sent.last)
        inFlight.cancel()
        XCTAssertEqual(cancelled, [cancelID])
        XCTAssertEqual(bus.pendingReplyCount, 0)
        XCTAssertEqual(received, [])

        var queued: [() -> Void] = []
        let deferred = HostLocation(bus: bus, deliver: { queued.append($0) }, cancel: { cancelled.append($0) })
        let pendingToken = deferred.requestFix(accuracy: .street) { received.append($0) }
        var lateReply = LoomPortalEvent()
        lateReply.kind = .replied
        lateReply.id = try XCTUnwrap(sent.last)
        lateReply.code = 2
        bus.receive(lateReply)
        XCTAssertEqual(queued.count, 1)
        pendingToken.cancel()
        queued.forEach { $0() }
        XCTAssertEqual(received, [])
        XCTAssertEqual(cancelled, [cancelID])
    }

    func testPendingNotificationRepliesAreAnsweredWhenBusDisconnects() {
        var sentCount = 0
        let center = HostNotifications(connection: 1, state: .connecting, sendPost: { _, _, _ in
            sentCount += 1
            return LoomNotificationSendResult(ticket: UInt64(sentCount), status: .ok)
        })
        var answers: [String] = []
        let settled = expectation(description: "disconnect")
        settled.expectedFulfillmentCount = 3
        center.requestAuthorization {
            answers.append($0 ? "auth:ok" : "auth:no")
            settled.fulfill()
        }
        center.authorizationStatus {
            answers.append($0 == .unsupported ? "status:unsupported" : "status:other")
            settled.fulfill()
        }
        center.post(PlatformNotificationRequest(identifier: "1", title: "Hi", body: "Body")) {
            answers.append(($0 as? DesktopNotificationError) == .cancelled ? "post:cancelled" : "post:other")
            settled.fulfill()
        }

        XCTAssertEqual(sentCount, 1)
        XCTAssertEqual(center.waitingAuthCount, 2)
        XCTAssertEqual(center.pendingCompletionCount, 1)
        XCTAssertTrue(answers.isEmpty)

        var wakes = 0
        HostMainQueue.wake = { wakes += 1 }
        var lost = LoomNotificationEvent()
        lost.kind = .lost
        center.receive(lost)

        XCTAssertFalse(center.isSupported)
        XCTAssertEqual(center.waitingAuthCount, 0)
        XCTAssertEqual(center.pendingCompletionCount, 0)
        XCTAssertEqual(center.recordCount, 0)
        XCTAssertGreaterThan(wakes, 0)
        wait(for: [settled], timeout: 5)
        XCTAssertEqual(answers.sorted(), ["auth:no", "post:cancelled", "status:unsupported"])

        let lateAuth = expectation(description: "lateAuth")
        center.authorizationStatus {
            XCTAssertEqual($0, .unsupported)
            lateAuth.fulfill()
        }
        wait(for: [lateAuth], timeout: 5)

        let failing = HostNotifications(connection: 0, state: .unavailable)
        let failedAuth = expectation(description: "failedAuth")
        let failedPost = expectation(description: "failedPost")
        failing.requestAuthorization {
            XCTAssertFalse($0)
            failedAuth.fulfill()
        }
        failing.post(PlatformNotificationRequest(identifier: "2", title: "Hi", body: "Body")) {
            XCTAssertEqual($0 as? DesktopNotificationError, .unavailable)
            failedPost.fulfill()
        }
        wait(for: [failedAuth, failedPost], timeout: 5)
        XCTAssertEqual(failing.pendingCompletionCount, 0)
    }

    func testNotificationsPreserveUserInfoAndReleaseOnDeinit() {
        final class Delegate: PlatformNotificationsDelegate {
            var delivered: [PlatformDeliveredNotification] = []
            var responses: [(PlatformDeliveredNotification, PlatformNotificationResponse)] = []
            var onResponse: (() -> Void)?
            func platformNotificationDelivered(_ notification: PlatformDeliveredNotification) { delivered.append(notification) }
            func platformNotification(_ notification: PlatformDeliveredNotification, didReceive response: PlatformNotificationResponse) {
                responses.append((notification, response))
                onResponse?()
            }
        }
        let delegate = Delegate()
        let center = HostNotifications(connection: 1, state: .ready, sendPost: { _, _, _ in
            LoomNotificationSendResult(ticket: 7, status: .ok)
        })
        center.delegate = delegate
        let done = expectation(description: "response")
        delegate.onResponse = { done.fulfill() }
        center.post(PlatformNotificationRequest(identifier: "a", title: "Hi", body: "Body", userInfo: ["accountId": Int64(7), "timestamp": Int32(9)]), completion: nil)
        XCTAssertEqual(center.recordCount, 1)

        var deliveredEvent = LoomNotificationEvent()
        deliveredEvent.kind = .delivered
        deliveredEvent.ticket = 7
        center.receive(deliveredEvent)

        var openedEvent = LoomNotificationEvent()
        openedEvent.kind = .opened
        openedEvent.ticket = 7
        center.receive(openedEvent)

        var releasedEvent = LoomNotificationEvent()
        releasedEvent.kind = .released
        releasedEvent.ticket = 7
        center.receive(releasedEvent)
        XCTAssertEqual(center.recordCount, 0)

        wait(for: [done], timeout: 5)
        XCTAssertEqual(delegate.delivered.first?.userInfo["accountId"] as? Int64, 7)
        XCTAssertEqual(delegate.delivered.first?.userInfo["timestamp"] as? Int32, 9)
        XCTAssertEqual(delegate.responses.first?.0.userInfo["accountId"] as? Int64, 7)

        let released = expectation(description: "deinit")
        released.expectedFulfillmentCount = 4
        var results: [String] = []
        do {
            let temporary = HostNotifications(connection: 2, state: .connecting, sendPost: { _, _, _ in
                LoomNotificationSendResult(ticket: 1, status: .ok)
            })
            temporary.requestAuthorization {
                XCTAssertFalse($0)
                results.append("access")
                released.fulfill()
            }
            temporary.authorizationStatus {
                XCTAssertEqual($0, .unsupported)
                results.append("status")
                released.fulfill()
            }
            temporary.soundsEnabled {
                XCTAssertFalse($0)
                results.append("sounds")
                released.fulfill()
            }
            temporary.post(PlatformNotificationRequest(identifier: "m", title: "", body: "")) {
                XCTAssertEqual($0 as? DesktopNotificationError, .cancelled)
                results.append("post")
                released.fulfill()
            }
        }
        wait(for: [released], timeout: 5)
        XCTAssertEqual(results.sorted(), ["access", "post", "sounds", "status"])
    }

    func testHostCapturePermissionsCachesGrantHandlesAudioAndDelegatesWithoutPortal() throws {
        var sent: [UInt32] = []
        let bus = HostPortalBus(connected: true) { sent.append($0) }
        let permissions = HostCapturePermissions(bus: bus, deliver: { $0() })
        var answers: [Bool] = []

        XCTAssertEqual(permissions.status(of: .audio), .granted)
        XCTAssertEqual(permissions.status(of: .video), .undetermined)
        permissions.request(.audio) { answers.append($0) }
        XCTAssertEqual(answers, [true])
        XCTAssertTrue(sent.isEmpty)

        permissions.request(.video) { answers.append($0) }
        var denied = LoomPortalEvent()
        denied.kind = .replied
        denied.id = try XCTUnwrap(sent.last)
        denied.code = 1
        bus.receive(denied)
        XCTAssertEqual(permissions.status(of: .video), .denied)
        XCTAssertEqual(answers, [true, false])

        permissions.request(.video) { answers.append($0) }
        var granted = LoomPortalEvent()
        granted.kind = .replied
        granted.id = try XCTUnwrap(sent.last)
        granted.code = 0
        bus.receive(granted)
        XCTAssertEqual(permissions.status(of: .video), .granted)
        XCTAssertEqual(answers, [true, false, true])

        permissions.request(.video) { answers.append($0) }
        XCTAssertEqual(sent.count, 2)
        XCTAssertEqual(answers, [true, false, true, true])

        let withoutPortal = HostCapturePermissions(bus: nil, base: HeadlessCapturePermissions(statuses: [.video: .denied]), deliver: { $0() })
        XCTAssertEqual(withoutPortal.status(of: .audio), .granted)
        XCTAssertEqual(withoutPortal.status(of: .video), .denied)
        var audioGranted = false
        withoutPortal.request(.audio) { audioGranted = $0 }
        XCTAssertTrue(audioGranted)
    }

    private func assertWakes(_ name: String, _ ask: () -> Void) {
        let woken = expectation(description: name)
        HostMainQueue.wake = { woken.fulfill() }
        ask()
        wait(for: [woken], timeout: 5)
    }
}
