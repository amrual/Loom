import CLoomHost
import HostInput
import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class LinuxPlatformTests: XCTestCase {
    func testServicesWithoutALinuxVersionComeFromTheInstalledPlatform() {
        let base = Platform.current
        let platform = LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle())
        XCTAssertTrue(platform.mediaControls === base.mediaControls)
        XCTAssertTrue(platform.accessibility === base.accessibility)
        XCTAssertTrue(platform.capturePermissions === base.capturePermissions)
        XCTAssertTrue(platform.location === base.location)
        XCTAssertTrue(platform.userVerification === base.userVerification)
        XCTAssertTrue(platform.mapSnapshots === base.mapSnapshots)
        XCTAssertTrue(platform.formulaFonts === base.formulaFonts)
        XCTAssertEqual(platform.biometricsAvailable, base.biometricsAvailable)
        XCTAssertEqual(platform.distanceString(meters: 1_500), base.distanceString(meters: 1_500))
        let sound = PlatformAACEncoderConfiguration(outputSampleRate: 48_000, outputChannels: 2, bitRate: 128_000)
        XCTAssertEqual(platform.makeAACEncoder(sound) == nil, base.makeAACEncoder(sound) == nil)
        let video = PlatformH264EncoderConfiguration(width: 320, height: 240, frameRate: 30, keyFrameInterval: 30, bitRate: 500_000, timescale: 600)
        XCTAssertEqual(platform.makeH264Encoder(video) == nil, base.makeH264Encoder(video) == nil)
        let helper = IsolatedHelper(name: "helper", operations: [.echo])
        XCTAssertTrue(platform.isolatedService(helper) === base.isolatedService(helper))
    }

    func testTextIsMeasuredWithTheInstalledFonts() throws {
        let fonts = LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle()).fonts
        XCTAssertTrue(fonts is LinuxFonts)
        let face = fonts.typeface(named: nil, size: 20)
        try XCTSkipIf(face.glyphCount == 0, "no known font is installed")
        XCTAssertLessThan(face.width(of: "ii"), face.width(of: "WW"))
        XCTAssertFalse(face.renders("\u{10FFFF}"))
    }

    func testTheUsageOfThisProcessComesFromTheKernel() throws {
        let usage = LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle()).processUsage
        try XCTSkipUnless(FileManager.default.fileExists(atPath: "/proc/self/stat"))
        XCTAssertGreaterThan(try XCTUnwrap(usage.memoryBytes), 1 << 20)
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(usage.cpuSeconds), 0)
    }

    func testTheApplicationMakesATrayItemOnTheBus() throws {
        let base = Platform.current.application, tray = HostStatusItem(deliver: HostMainQueue.async)
        let application = LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle(), statusItem: { tray }).application
        let item = try XCTUnwrap(application.makeStatusItem())
        XCTAssertTrue(item === tray)
        item.setTooltip("2 unread")
        item.remove()
        application.dockBadgeLabel = "2"
        defer { base.dockBadgeLabel = nil }
        XCTAssertEqual(base.dockBadgeLabel, "2")
    }

    func testDisplayStaysAwakeThroughThePortal() throws {
        let bus = DesktopPortal(), base = Platform.current.application
        let application = LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle(), awake: bus).application
        XCTAssertEqual(application.isRunning, base.isRunning)
        XCTAssertEqual(application.makeStatusItem() == nil, base.makeStatusItem() == nil)

        let request = try XCTUnwrap(application.keepDisplayAwake(reason: "Video Playing"))
        XCTAssertEqual(bus.reasons, ["Video Playing"])
        request.cancel()
        request.cancel()
        XCTAssertEqual(bus.closed, ["/request/1"])
    }

    func testACameraDenialNeverFallsThroughToTheDevice() throws {
        var sent: [UInt32] = []
        let bus = HostPortalBus(connected: true) { sent.append($0) }
        let platform = LinuxPlatform(portal: bus, notifications: nil, monitors: nil, idle: idle())
        XCTAssertTrue(platform.captureDevices is HostCaptureDevices)
        let session = try XCTUnwrap(platform.makeCameraSession(uniqueID: "missing"))
        var events: [PlatformCameraEvent] = []
        let denied = expectation(description: "permission denied")
        session.start { events.append($0); denied.fulfill() }
        XCTAssertTrue(events.isEmpty)
        bus.receive(reply(try XCTUnwrap(sent.last), code: 1))
        wait(for: [denied], timeout: 5)
        XCTAssertEqual(events, [.failed(.permissionDenied)])
        session.start { events.append($0) }
        XCTAssertEqual(events, [.failed(.permissionDenied), .failed(.permissionDenied)])
        XCTAssertEqual(sent.count, 1)
    }

    func testACancelledCameraRequestDropsTheGrantAndResolvesTheDeviceOnRestart() throws {
        var sent: [UInt32] = []
        let bus = HostPortalBus(connected: true) { sent.append($0) }
        let platform = LinuxPlatform(portal: bus, notifications: nil, monitors: nil, idle: idle())
        let session = try XCTUnwrap(platform.makeCameraSession(uniqueID: "missing"))
        session.start { _ in XCTFail("stopped session") }
        session.stop()
        let removed = expectation(description: "device removed")
        session.start {
            XCTAssertEqual($0, .failed(.deviceRemoved))
            removed.fulfill()
        }
        for id in sent { bus.receive(reply(id, code: 0)) }
        wait(for: [removed], timeout: 5)
        XCTAssertEqual(platform.capturePermissions.status(of: .video), .granted)
    }

    func testTheCameraIsAskedForThroughThePortal() throws {
        var sent: [UInt32] = []
        let bus = HostPortalBus(connected: true) { sent.append($0) }
        let permissions = LinuxPlatform(portal: bus, notifications: nil, monitors: nil, idle: idle()).capturePermissions
        XCTAssertEqual(permissions.status(of: .video), .undetermined)
        XCTAssertEqual(permissions.status(of: .audio), .granted)
        for code in [UInt32(1), 0] {
            let answered = expectation(description: "answer \(code)")
            permissions.request(.video) {
                XCTAssertEqual($0, code == 0)
                answered.fulfill()
            }
            bus.receive(reply(try XCTUnwrap(sent.last), code: code))
            wait(for: [answered], timeout: 5)
            XCTAssertEqual(permissions.status(of: .video), code == 0 ? .granted : .denied)
        }
        XCTAssertEqual(Set(sent).count, 2)
    }

    func testWithoutAPortalTheMicrophoneIsGrantedAndTheCameraAsksTheServiceUnderIt() {
        for camera in [PlatformPermissionStatus.granted, .denied] {
            let permissions = LinuxPlatform.capturePermissions(portal: nil, base: HeadlessCapturePermissions(statuses: [.video: camera]))
            for (device, status) in [(PlatformCaptureDevice.audio, PlatformPermissionStatus.granted), (.video, camera)] {
                XCTAssertEqual(permissions.status(of: device), status)
                let answered = expectation(description: "answer")
                permissions.request(device) {
                    XCTAssertEqual($0, status == .granted)
                    answered.fulfill()
                }
                wait(for: [answered], timeout: 5)
            }
        }
    }

    func testAWaylandSessionOffersTheOneSourceOfThePortalForSharingTheScreen() {
        let wayland = ["XDG_SESSION_TYPE": "wayland", "WAYLAND_DISPLAY": "wayland-0"]
        func sharing(_ types: UInt32?, _ environment: [String: String], bus: Bool = true) -> PlatformScreenSharing? {
            let cast = ScreenCast(types: types)
            return LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle(), screenCast: bus ? cast : nil, environment: environment).screenSharing
        }
        XCTAssertEqual(sharing(3, wayland)?.sources().map(\.id), ["desktop_capturer_pipewire"])
        XCTAssertEqual(sharing(1, wayland)?.sources().map(\.id), ["desktop_capturer_pipewire"])
        XCTAssertEqual(sharing(0, wayland)?.sources().map(\.id), [])
        XCTAssertEqual(sharing(nil, wayland)?.sources().map(\.id), [])
        XCTAssertNil(sharing(3, [:]), "no Wayland session")
        XCTAssertFalse(sharing(3, ["XDG_SESSION_TYPE": "x11", "DISPLAY": ":0"])?.sources().contains { $0.id == "desktop_capturer_pipewire" } ?? false, "an X11 session lists its own screens")
        XCTAssertNil(sharing(3, wayland, bus: false), "without the portal there is nothing to ask")
    }

    func testWhatTheServicesUnderThePlatformShareIsPassedOn() {
        let base = Platform.current
        let listed = ListedSharing()
        Platform.install(Platform.headless(screenSharing: listed))
        defer { Platform.install(base) }
        let wayland = ["XDG_SESSION_TYPE": "wayland", "WAYLAND_DISPLAY": "wayland-0"]
        XCTAssertTrue(LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle(), screenCast: ScreenCast(types: 3), environment: wayland).screenSharing === listed, "the list under it comes first, also in a Wayland session")
        XCTAssertTrue(LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle(), environment: [:]).screenSharing === listed)
    }

    func testAShortageOfMemoryReachesTheMainQueueAndWakesTheWindow() {
        let wake = HostMainQueue.wake
        defer { HostMainQueue.wake = wake }
        let woken = expectation(description: "woken")
        woken.assertForOverFulfill = false
        HostMainQueue.wake = { woken.fulfill() }
        let platform = LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle())
        let warned = expectation(description: "warned")
        warned.assertForOverFulfill = false
        let observation = platform.memoryPressure.observe(on: .main) { _ in
            XCTAssertTrue(Thread.isMainThread)
            warned.fulfill()
        }
        HostMemoryPressure.levels.notify(.critical)
        wait(for: [woken, warned], timeout: 5)
        observation.cancel()
        XCTAssertEqual(HostMemoryPressure.levels.count, 0)
    }

    func testACancelledObserverMissesAShortageThatIsOnItsWay() {
        let wake = HostMainQueue.wake
        defer { HostMainQueue.wake = wake }
        let woken = DispatchSemaphore(value: 0)
        HostMainQueue.wake = { woken.signal() }
        let platform = LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle())
        let observation = platform.memoryPressure.observe(on: .main) { _ in XCTFail("cancelled") }
        HostMemoryPressure.levels.notify(.critical)
        XCTAssertEqual(woken.wait(timeout: .now() + 5), .success)
        observation.cancel()
        settle()
    }

    func testNetworkPathFollowsThePortalUntilCancelled() throws {
        var asked: [UInt32] = []
        let bus = HostPortalBus(connected: true) { asked.append($0) }
        let platform: PlatformServicing = LinuxPlatform(portal: bus, notifications: nil, monitors: nil, idle: idle(), address: { nil })
        var paths: [PlatformNetworkPath] = []
        let observation = platform.network.observePath(on: .main) { path in
            XCTAssertTrue(Thread.isMainThread)
            paths.append(path)
        }
        let id = try XCTUnwrap(asked.first)
        bus.receive(reading(id, connected: true))
        settle()
        XCTAssertEqual(paths, [PlatformNetworkPath(isConnected: true, isMetered: false)])
        bus.receive(reading(id, connected: false, metered: true))
        settle()
        XCTAssertEqual(paths.last, PlatformNetworkPath(isConnected: false, isMetered: true))
        bus.receive(reading(id, connected: false, code: .max))
        settle()
        XCTAssertEqual(paths.last, .unknown)
        XCTAssertEqual(paths.count, 3)
        observation.cancel()
        bus.receive(reading(id, connected: true))
        settle()
        XCTAssertEqual(paths.count, 3)
        XCTAssertEqual(asked, [id])
    }

    func testAnotherNetworkIsReportedWhileThePortalStaysConnected() throws {
        var asked: [UInt32] = []
        let bus = HostPortalBus(connected: true) { asked.append($0) }
        let cable = Data([10, 0, 0, 2]), radio = Data([192, 168, 1, 7])
        var address: Data? = cable
        let platform = LinuxPlatform(portal: bus, notifications: nil, monitors: nil, idle: idle(), address: { address })
        var paths: [PlatformNetworkPath] = []
        let observation = platform.network.observePath(on: .main) { paths.append($0) }
        let id = try XCTUnwrap(asked.first)
        bus.receive(reading(id, connected: true))
        settle()
        address = radio
        bus.receive(reading(id, connected: true))
        settle()
        XCTAssertEqual(paths, [cable, radio].map { PlatformNetworkPath(isConnected: true, isMetered: false, address: $0) })
        observation.cancel()
    }

    func testTheProxyIsTheOneOfTheSystem() {
        for portal in [nil, HostPortalBus()] {
            XCTAssertTrue(LinuxPlatform(portal: portal, notifications: nil, monitors: nil, idle: idle()).systemProxy as? HostProxy === HostProxy.system)
        }
    }

    func testTheAddressComesFromTheRoutesOfTheSystem() {
        XCTAssertEqual(HostAddress.current(), HostAddress.current())
        XCTAssertTrue([nil, 16].contains(HostAddress.current()?.count))
    }

    func testThePlatformShowsTheAppearanceAndTheReaderOfTheSystem() {
        let appearance = HostAppearance(), reader = HostAccessibility(appearance: appearance, isReading: true)
        for portal in [HostPortalBus(), nil] {
            appearance.receive(LoomAppearance(), look: false, display: false)
            let platform = LinuxPlatform(portal: portal, notifications: nil, monitors: nil, idle: idle(), accessibility: reader, appearance: appearance)
            let application = platform.application, accessibility = platform.accessibility
            XCTAssertTrue(accessibility === reader)
            XCTAssertTrue(accessibility.voiceOverEnabled)
            XCTAssertEqual(application.effectiveAppearance, .light)
            XCTAssertNil(application.accentColor)
            var events: [String] = []
            let observations = [application.observeAppearance { events.append("appearance") }, accessibility.observeDisplayOptions { events.append("display") }]
            appearance.receive(LoomAppearance(red: 0.25, green: 0.5, blue: 1, alpha: 1, dark: true, reduced_motion: true, reduced_transparency: true), look: true, display: true)
            settle()
            XCTAssertEqual(events, ["appearance", "display"])
            XCTAssertEqual(application.effectiveAppearance, .dark)
            XCTAssertEqual(application.accentColor?.red, 0.25)
            XCTAssertTrue(accessibility.reduceMotion && accessibility.reduceTransparency)
            observations.forEach { $0.cancel() }
        }
    }

    func testWithoutAPortalTheAppearanceComesFromTheInstalledPlatform() {
        let base = Platform.current
        let application = LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle()).application
        XCTAssertFalse(application === base.application)
        XCTAssertEqual(application.effectiveAppearance, base.application.effectiveAppearance)
        XCTAssertEqual(application.accentColor == nil, base.application.accentColor == nil)
    }

    func testWithoutAPortalTheInstalledPlatformKeepsTheDisplayAwake() {
        let application = LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle()).application
        XCTAssertEqual(application.keepDisplayAwake(reason: "Video Playing") == nil, Platform.current.application.keepDisplayAwake(reason: "Video Playing") == nil)
    }

    func testIdleTimeComesFromTheReadings() {
        let platform = LinuxPlatform(portal: nil, notifications: nil, monitors: nil, idle: idle(mutter: 90_000))
        XCTAssertEqual(platform.input.idleTime, 90)
        XCTAssertEqual(platform.input.interactionIdleTime, 90)
    }

    func testEitherVariableMarksAWaylandSession() {
        XCTAssertTrue(LinuxPlatform.isWaylandSession(["XDG_SESSION_TYPE": "wayland"]))
        XCTAssertTrue(LinuxPlatform.isWaylandSession(["WAYLAND_DISPLAY": "wayland-0"]))
        XCTAssertFalse(LinuxPlatform.isWaylandSession(["XDG_SESSION_TYPE": "x11", "WAYLAND_DISPLAY": "", "DISPLAY": ":0"]))
        XCTAssertFalse(LinuxPlatform.isWaylandSession([:]))
    }

    func testTheWorkspaceReportsTheEventsOfTheSession() {
        let session = HostSession()
        let workspace = LinuxPlatform(portal: HostPortalBus(connected: true), notifications: nil, monitors: nil, idle: idle(), session: session).workspace
        var events: [PlatformWorkspaceEvent] = []
        let observations = PlatformWorkspaceEvent.allCases.map { event in workspace.observe(event) { events.append(event) } }
        session.receive(16 | 128, lock: 1, delay: 0)
        settle()
        XCTAssertEqual(events, [.screenDidLock, .sessionDidResignActive])
        observations.forEach { $0.cancel() }
    }

    func testHostWorkspaceRoutesOpenRevealSettingsAndSessionEvents() throws {
        var opened: [String] = []
        var revealed: [String] = []
        var settings: [UInt32] = []
        var accept = true
        let session = HostSession()
        let host = HostWorkspace(
            base: Platform.headless().workspace,
            sessionEvents: session,
            deliver: { $0() },
            openTarget: { opened.append($0); return accept },
            revealPaths: { revealed.append($0) },
            openSettingsPage: { settings.append($0); return $0 < 3 }
        )
        let platform = LinuxPlatform(portal: HostPortalBus(connected: true), notifications: nil, monitors: nil, idle: idle(), workspaceHost: host)
        let workspace = platform.workspace
        XCTAssertTrue(workspace === host)

        let link = try XCTUnwrap(URL(string: "https://example.org/a%20b?q=1#c"))
        let file = URL(fileURLWithPath: "/tmp/example.txt")
        let second = URL(fileURLWithPath: "/tmp/second.txt")
        XCTAssertTrue(workspace.open(link))
        XCTAssertTrue(workspace.open(file))
        XCTAssertTrue(workspace.openFile("/tmp/example.txt"))
        XCTAssertEqual(opened, [link.absoluteString, "/tmp/example.txt", "/tmp/example.txt"])

        accept = false
        XCTAssertFalse(workspace.open(link))
        XCTAssertFalse(workspace.openFile("/tmp/example.txt"))

        opened = []
        XCTAssertFalse(workspace.openFile(""))
        XCTAssertFalse(workspace.openFile("a\0b"))
        for raw in ["javascript:alert(1)", "https:/missing", "file://remote/etc", "file:///etc%00x"] {
            XCTAssertFalse(workspace.open(try XCTUnwrap(URL(string: raw))), raw)
        }
        XCTAssertEqual(opened, [])

        let invalid = try ["javascript:alert(1)", "file://remote/etc", "file:///etc%00x"].map { try XCTUnwrap(URL(string: $0)) }
        workspace.activateFileViewerSelecting(invalid)
        XCTAssertEqual(revealed, [])
        workspace.activateFileViewerSelecting(invalid + [file, second])
        XCTAssertEqual(revealed, ["/tmp/example.txt\n/tmp/second.txt"])

        let pages: [PlatformSettingsPage] = [.notifications, .microphone, .camera, .speechRecognition, .sharing, .accessibility, .inputMonitoring, .storage]
        for (index, page) in pages.enumerated() {
            XCTAssertEqual(workspace.openSettings(page), index < 3)
        }
        XCTAssertEqual(settings, [0, 1, 2, 3, 4, 5, 6, 7])

        var events: [PlatformWorkspaceEvent] = []
        let observation = workspace.observe(.screenDidLock) { events.append(.screenDidLock) }
        session.receive(16, lock: 1, delay: 0)
        settle()
        XCTAssertEqual(events, [.screenDidLock])
        XCTAssertEqual(workspace.isScreenLocked, true)
        observation.cancel()

        let installed = LinuxPlatform(portal: HostPortalBus(connected: true), notifications: nil, monitors: nil, idle: idle())
        XCTAssertTrue(installed.workspace is HostWorkspace)
    }

    private final class ListedSharing: PlatformScreenSharing {
        func sources() -> [PlatformShareSource] { [] }
        func observeSources(_ handler: @escaping ([PlatformShareSource]) -> Void) -> PlatformObservation { PlatformBlockObservation {} }
        func preview(of id: String, _ settings: PlatformSharePreviewSettings) -> PlatformSharePreview? { nil }
    }

    private final class ScreenCast: PortalScreenCastBus {
        let types: UInt32?
        init(types: UInt32?) { self.types = types }
        func availableSourceTypes(reply: @escaping (UInt32?) -> Void) { reply(types) }
    }

    private final class DesktopPortal: PortalInhibitBus {
        var reasons: [String] = []
        var closed: [String] = []

        func inhibitIdle(token: String, reason: String, reply: @escaping (String?) -> Void) {
            reasons.append(reason)
            reply("/request/\(reasons.count)")
        }
        func close(handle: String) { closed.append(handle) }
        func onServiceLoss(_ handler: @escaping () -> Void) -> PlatformObservation { PlatformBlockObservation {} }
    }

    private func reply(_ id: UInt32, code: UInt32) -> LoomPortalEvent {
        var event = LoomPortalEvent()
        event.kind = .replied
        event.id = id
        event.code = code
        return event
    }

    private func reading(_ id: UInt32, connected: Bool, metered: Bool = false, code: UInt32 = 0) -> LoomPortalEvent {
        var event = LoomPortalEvent()
        event.kind = .networkChanged
        event.id = id
        event.code = code
        event.network = LoomPortalNetwork(connected: connected, metered: metered)
        return event
    }

    private func settle() {
        let settled = expectation(description: "settled")
        DispatchQueue.main.async { settled.fulfill() }
        wait(for: [settled], timeout: 5)
    }

    private func idle(mutter: UInt64? = nil) -> () -> TimeInterval {
        { mutter.map { TimeInterval($0) / 1000 } ?? 0 }
    }
}
