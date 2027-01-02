import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomCoreAnimation
@testable import LoomUI

final class FramePacingTests: LoomUITestCase {
    override func tearDown() {
        LoomFramePacing.mode = .auto
        LoomFramePacing.systemCapped = false
        super.tearDown()
    }

    func testModeSettings() {
        XCTAssertEqual(LoomFrameRateMode(setting: "auto"), .auto)
        XCTAssertEqual(LoomFrameRateMode(setting: "60"), .fixed(60))
        XCTAssertEqual(LoomFrameRateMode(setting: "120"), .native)
        XCTAssertEqual(LoomFrameRateMode(setting: "NATIVE"), .native)
        XCTAssertEqual(LoomFrameRateMode(setting: "40"), .fixed(40))
        XCTAssertEqual(LoomFrameRateMode(setting: "24"), .fixed(24))
        XCTAssertEqual(LoomFrameRateMode(setting: "10"), .fixed(10))
        XCTAssertNil(LoomFrameRateMode(setting: "fast"))
        XCTAssertNil(LoomFrameRateMode(setting: nil))
    }

    private func makeView(source: String = #"Rect().frame(height: 100)"#) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 400, encoded: true)
        shown(view)
        view.frameClock.visibilityOverride = true
        return view
    }

    private var screenRate: Float { Float(NSScreen.main?.maximumFramesPerSecond ?? 60) }

    func testHalvedFastClockAsksForASteadySixty() throws {
        guard #available(macOS 14.0, *) else { return }
        let view = try makeView()
        let stop = view.frameClock.add(maxFps: 0, fast: true) { _ in }
        defer { stop() }
        let clock = try XCTUnwrap(view.frameClock)
        LoomFramePacing.mode = .fixed(60)
        let high = Float(view.window?.screen?.maximumFramesPerSecond ?? 60) >= LoomFramePacing.pacedScreenRate
        XCTAssertEqual(clock.ratePreference, high ? LoomFrameRatePreference.steady(60) : nil)
        LoomFramePacing.mode = .native
        let full = LoomFrameRatePreference.fast(screenRate: Float(view.window?.screen?.maximumFramesPerSecond ?? 60), lowPower: ProcessInfo.processInfo.isLowPowerModeEnabled)
        XCTAssertEqual(clock.ratePreference, full)
        LoomFramePacing.mode = .auto
        LoomFramePacing.systemCapped = true
        XCTAssertEqual(clock.ratePreference, high ? LoomFrameRatePreference.steady(60) : nil)
        LoomFramePacing.systemCapped = false
        if !ProcessInfo.processInfo.isLowPowerModeEnabled { XCTAssertEqual(clock.ratePreference, full) }
    }

    func testHalvedClockCapsUnboundedSubscribersButNotSlowOnes() throws {
        guard #available(macOS 14.0, *) else { return }
        let view = try makeView()
        let clock = try XCTUnwrap(view.frameClock)
        let high = Float(view.window?.screen?.maximumFramesPerSecond ?? 60) >= LoomFramePacing.pacedScreenRate
        LoomFramePacing.mode = .fixed(60)
        let stopUnbounded = clock.add(maxFps: 0) { _ in }
        XCTAssertEqual(clock.ratePreference, high ? LoomFrameRatePreference(minimum: 10, maximum: 60, preferred: 60) : nil)
        stopUnbounded()
        let stopSlow = clock.add(maxFps: 30) { _ in }
        XCTAssertEqual(clock.ratePreference, LoomFrameRatePreference(minimum: 10, maximum: 30, preferred: 30))
        stopSlow()
    }

    func testModeAndSystemChangesBumpTheGenerationARunningClockChecks() throws {
        guard #available(macOS 14.0, *) else { return }
        let view = try makeView()
        let stop = view.frameClock.add(maxFps: 0, fast: true) { _ in }
        defer { stop() }
        let clock = try XCTUnwrap(view.frameClock)
        XCTAssertTrue(clock.isRunning)
        let high = Float(view.window?.screen?.maximumFramesPerSecond ?? 60) >= LoomFramePacing.pacedScreenRate
        var generation = LoomFramePacing.generation
        LoomFramePacing.mode = .fixed(60)
        XCTAssertNotEqual(LoomFramePacing.generation, generation)
        generation = LoomFramePacing.generation
        LoomFramePacing.mode = .fixed(60)
        XCTAssertEqual(LoomFramePacing.generation, generation)
        clock.refresh()
        XCTAssertEqual(clock.rateDivisor, high ? 2 : 1)
        LoomFramePacing.mode = .native
        LoomFramePacing.systemCapped = true
        clock.refresh()
        XCTAssertEqual(clock.rateDivisor, 1)
        LoomFramePacing.mode = .auto
        clock.refresh()
        XCTAssertEqual(clock.rateDivisor, high ? 2 : 1)
        LoomFramePacing.systemCapped = false
        clock.refresh()
        XCTAssertEqual(clock.rateDivisor, 1)
    }

    private func scrollView() throws -> (LoomMacPageView, Element) {
        let view = try makeView(source: #"""
        ScrollView {
            VStack(spacing: 0) {
                for r in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20] key r {
                    Rect().frame(height: 100).fillWidth()
                }
            }
        }
        """#)
        var scroll: Element?
        view.tree.forEachDescendant { if $0.kind == .scroll, scroll == nil { scroll = $0 } }
        if view.tree.kind == .scroll { scroll = view.tree }
        return (view, try XCTUnwrap(scroll))
    }

    func testScrolledDistanceDoesNotDependOnTheTickRate() throws {
        guard #available(macOS 14.0, *) else { return }
        var distances: [CGFloat] = []
        for ticksPerEvents in [1, 2] {
            let (view, e) = try scrollView()
            var clock = Date().timeIntervalSince1970
            view.onUnconsumedScrollWheel = { _ in XCTFail("the list did not take the event"); return true }
            view.scrollWheel(with: try continuousWheel(phase: 1), at: .zero)
            for i in 0..<24 {
                view.scrollWheel(with: try continuousWheel(phase: 2, y: -12), at: .zero)
                clock += 1.0 / 120
                if (i + 1) % ticksPerEvents == 0 { _ = view.display.advance(to: clock) }
            }
            _ = view.display.advance(to: clock + 1.0 / 120)
            distances.append(e.scrollOffset.y)
            view.scrollWheel(with: try continuousWheel(phase: 4), at: .zero)
        }
        XCTAssertEqual(distances, [288, 288])
    }
}
