#if LOOM_PLATFORM_SERVICES
import Foundation
import PlatformServices
import PlatformWindows
import XCTest
@testable import WindowsClipboard
#if os(Windows)
import CLoomHost
import WinSDK
#endif

final class ApplicationTests: XCTestCase {
    private var tell: (UInt64, Bool, Bool, Bool) -> Void = { _, _, _, _ in }
    private var end: () -> Void = {}
    private var requests: [String] = []
    private var events: [PlatformApplicationEvent] = []

    private lazy var control = HostWindowControl(
        observe: { (self.tell, self.end) = ($0, $1) }, badge: { self.requests.append("badge \($0)") }, flash: { self.requests.append("flash \($0)") },
        activate: { self.requests.append("activate") }, hide: { self.requests.append("hide") }, quit: { self.requests.append("quit") })

    private func report(_ window: UInt64 = 7, active: Bool = false, visible: Bool = true, minimized: Bool = false) { tell(window, active, visible, minimized) }

    private func run(_ body: @escaping (WindowsHostApplication, WindowsApplication) throws -> Void) {
        let host = WindowsHostApplication(base: Platform.current.application, makeStatusItem: nil, appearance: nil, control: control)
        requests = []
        let center = NotificationCenter(), application = WindowsApplication(host: host, center: center)
        let tokens = PlatformApplicationEvent.allCases.map { event in center.observe([application.notification(event)]) { self.events.append(event) } }
        defer { tokens.forEach { $0.cancel() } }
        XCTAssertTrue(host.run(application) {
            XCTAssertTrue(application.isRunning && host.windows.isEmpty)
            do { try body(host, application) } catch { XCTFail("\(error)") }
            return true
        })
        XCTAssertFalse(application.isRunning || application.isActive || application.isVisible)
        XCTAssertTrue(host.windows.isEmpty)
    }

    private func take() -> [PlatformApplicationEvent] {
        defer { events = [] }
        return events
    }

    func testTheApplicationFollowsItsWindow() {
        run { [self] host, application in
            XCTAssertFalse(application.isActive || application.isVisible)
            report(active: true)
            let window = try XCTUnwrap(host.windows.first)
            XCTAssertTrue(application.isActive && application.isVisible)
            report()
            XCTAssertTrue(!application.isActive && application.isVisible)
            XCTAssertEqual(take(), [.didFinishLaunching, .didBecomeActive, .didChangeOcclusionState, .willResignActive, .didResignActive])
            report(visible: false)
            XCTAssertTrue(host.windows.count == 1 && host.windows.first === window)
            XCTAssertFalse(application.isVisible || application.isHidden)
            XCTAssertEqual(take(), [.didChangeOcclusionState])
        }
        XCTAssertEqual(take(), [.willTerminate])
        report(active: true)
        XCTAssertTrue(events.isEmpty)
    }

    func testTheEndOfTheSessionIsReportedOnce() {
        run { [self] _, _ in
            end()
            XCTAssertEqual(take(), [.didFinishLaunching, .willTerminate])
            end()
        }
        XCTAssertTrue(events.isEmpty)
        XCTAssertEqual(requests, ["quit"])
    }

    func testOnlyAWindowThatTheAppPutAwayIsHidden() {
        run { [self] _, application in
            let shown = { self.report(active: true) }, minimized = { self.report(visible: false, minimized: true) }
            shown()
            minimized()
            XCTAssertFalse(application.isHidden || application.isVisible)
            shown()
            _ = take()

            application.hide()
            report()
            XCTAssertFalse(application.isHidden)
            minimized()
            XCTAssertTrue(application.isHidden)
            application.activate(ignoringOtherApps: true)
            XCTAssertTrue(application.isHidden)
            shown()
            XCTAssertTrue(application.isActive && !application.isHidden)
            XCTAssertEqual(take(), [.willResignActive, .didResignActive, .didHide, .didChangeOcclusionState, .didUnhide, .didBecomeActive, .didChangeOcclusionState])
            minimized()
            XCTAssertFalse(application.isHidden)
            shown()

            application.hide()
            application.activate(ignoringOtherApps: false)
            minimized()
            XCTAssertFalse(application.isHidden)
            application.hide()
            XCTAssertTrue(application.isHidden)
            shown()
            report(visible: false)
            XCTAssertFalse(application.isHidden)
            application.hide()
            XCTAssertTrue(application.isHidden)
            shown()
            XCTAssertFalse(application.isHidden)
            XCTAssertEqual(requests, ["hide", "activate", "hide", "activate", "hide", "hide"])
        }
    }

    func testTheKeyWindowIsObservedUntilItCloses() {
        run { [self] host, application in
            report(active: true)
            let key = try XCTUnwrap(application.keyWindow)
            var seen: [PlatformWindowEvent] = [], closed = 0
            let tokens = [application.observeWindow(key, PlatformWindowEvent.allCases) { seen.append($0) },
                          try XCTUnwrap(key as? WindowsParentWindow).observeClose { closed += 1 }]
            defer { tokens.forEach { $0.cancel() } }
            XCTAssertEqual((key as? WindowsParentWindow)?.windowHandle, 7)
            report(8)
            XCTAssertEqual(host.activeWindowHandle, 8)
            XCTAssertNil(application.keyWindow)
            XCTAssertEqual(application.windowState(key), PlatformWindowState(isVisible: true, isOrderedIn: true))
            report(visible: false, minimized: true)
            XCTAssertTrue(application.windowState(key).isMinimized)
            report(0, visible: false)
            XCTAssertEqual(seen, [.focus, .minimization, .occlusion, .close])
            XCTAssertEqual(closed, 1)
            XCTAssertTrue(host.windows.isEmpty && host.activeWindowHandle == 0)
            XCTAssertEqual(application.windowState(key), PlatformWindowState())
        }
    }

    func testAnObservationCancelledOnAnotherThreadEndsOnTheMainThread() {
        run { [self] host, _ in
            report()
            let window = try XCTUnwrap(host.windows.first as? WindowsParentWindow)
            var closed = 0
            func cancelElsewhere() {
                let token = window.observeClose { closed += 1 }, cancelled = DispatchSemaphore(value: 0)
                DispatchQueue.global().async {
                    token.cancel()
                    cancelled.signal()
                }
                cancelled.wait()
            }
            cancelElsewhere()
            let drained = expectation(description: "main")
            DispatchQueue.main.async { drained.fulfill() }
            wait(for: [drained], timeout: 5)
            cancelElsewhere()
            report(0, visible: false)
            XCTAssertEqual(closed, 1)
        }
    }

    func testRequestsReachTheWindow() {
        run { [self] _, application in
            application.activateCooperatively()
            XCTAssertEqual(requests, ["activate", "flash 3"])
            report()
            application.activateCooperatively()
            XCTAssertEqual(application.requestUserAttention(.informational), 1)
            XCTAssertEqual(application.requestUserAttention(.critical), 2)
            application.terminate()
            application.terminate()
            XCTAssertEqual(requests, ["activate", "flash 3", "activate", "flash 3", "flash 0", "quit"])
        }
    }

    func testTheLabelBecomesTheCountOfTheTaskbarButton() {
        let base = Platform.current.application, application = WindowsPlatform(FakeOwner(), window: control).application
        defer { base.dockBadgeLabel = nil }
        for label in ["3", "250", "new", "-1", nil] { application.dockBadgeLabel = label }
        XCTAssertEqual(requests, ["badge 0", "badge 3", "badge 250", "badge 0", "badge 0", "badge 0"])
    }

    func testThePlatformRunsTheLoopInItsApplication() {
        let saved = Platform.current
        defer { Platform.install(saved) }
        XCTAssertTrue(WindowsPlatform.run { !Platform.current.application.isRunning })
        Platform.install(WindowsPlatform(FakeOwner(), window: control))
        XCTAssertTrue(WindowsPlatform.run { Platform.current.application.isRunning })
        XCTAssertFalse(Platform.current.application.isRunning)
    }

    private final class Icon: PlatformApplicationIcon {
        let size = CGSize(width: 1, height: 1)
        func bitmap(pixelSize: CGSize) -> PlatformImage? { PlatformImage(width: 1, height: 1, pixels: PlatformPixels(premultipliedRGBA: Data([0, 0, 255, 255]))) }
    }

    func testTheWindowsGetTheIconOfTheApplicationAndItsReset() {
        var icons: [PlatformApplicationIcon?] = []
        let host = WindowsHostApplication(base: Platform.current.application, makeStatusItem: nil, appearance: nil, control: HostWindowControl(icon: { icons.append($0) }))
        let icon = Icon()
        host.icon = icon
        XCTAssertTrue(host.icon === icon)
        host.icon = nil
        XCTAssertNil(host.icon)
        XCTAssertEqual(icons.map { $0 === icon }, [true, false])
    }

    #if os(Windows)
    func testAWindowOpensWithTheChosenIconAndGivesItBack() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["LOOM_ICON_SMOKE"] == "1")
        let saved = Platform.current, title = "Loom icon test"
        defer { Platform.install(saved) }
        WindowsPlatform.install()
        loom_host_attend { WindowsPlatform.drain() }
        let application = Platform.current.application
        application.icon = Icon()
        var icons: [[Bool]] = []
        Thread.detachNewThread {
            func wait(_ shown: Bool) {
                var icon = [!shown, !shown]
                for _ in 0..<100 where icon != [shown, shown] {
                    Thread.sleep(forTimeInterval: 0.1)
                    guard let window = FindWindowW(nil, Array(title.utf16) + [0]) else { continue }
                    icon = [ICON_SMALL, ICON_BIG].map { SendMessageW(window, UINT(WM_GETICON), WPARAM($0), 0) != 0 }
                }
                icons.append(icon)
            }
            wait(true)
            WindowsPlatform.onMain { application.icon = nil }
            wait(false)
            WindowsPlatform.onMain { loom_host_quit() }
        }
        XCTAssertTrue(loom_host_run(title, 300, 200, ""))
        XCTAssertEqual(icons, [[true, true], [false, false]])
    }
    #endif
}
#endif
