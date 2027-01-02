#if LOOM_PLATFORM_SERVICES
import Foundation
import HostInput
import PlatformServices
import PlatformWindows
import XCTest
@testable import WindowsClipboard

final class PlatformTests: XCTestCase {
    #if os(Windows)
    func testCameraSessionsWaitForStartBeforeRequestingAccess() throws {
        let platform = WindowsPlatform(FakeOwner())
        XCTAssertTrue(platform.captureDevices === platform.captureDevices)
        let first = try XCTUnwrap(platform.makeCameraSession(uniqueID: "missing"))
        let second = try XCTUnwrap(platform.makeCameraSession(uniqueID: "missing"))
        XCTAssertFalse(first === second)
        first.stop()
        second.stop()
    }

    func testTheSystemProxyComesFromWindows() {
        XCTAssertTrue(WindowsPlatform(FakeOwner()).systemProxy as? HostProxy === HostProxy.system)
    }
    #endif

    func testRegistryAndNamedBoards() {
        let saved = Platform.current
        defer { Platform.install(saved) }
        let owner = FakeOwner()
        Platform.install(WindowsPlatform(owner))
        let host = Platform.current
        let general = host.pasteboard
        let helper = IsolatedHelper(name: "helper", operations: [.echo])
        XCTAssertTrue(host.isolatedService(helper) === host.isolatedService(helper))
        XCTAssertTrue(general.copy("system 👋"))
        XCTAssertEqual(owner.types, [.string])
        XCTAssertEqual(general.string(forType: .string), "system 👋")
        let count = general.changeCount
        let drag = host.pasteboard(named: "drag")
        XCTAssertTrue(drag.copy("local"))
        XCTAssertTrue(host.pasteboard(named: "drag") === drag)
        XCTAssertEqual(host.pasteboard(named: "drag").string(forType: .string), "local")
        XCTAssertNil(host.pasteboard(named: "other").string(forType: .string))
        XCTAssertEqual(general.changeCount, count)
        XCTAssertEqual(general.string(forType: .string), "system 👋")
        XCTAssertEqual(host.screens.captureAvailable, host.screenSharing != nil)
    }

    func testServicesWithoutAWindowsVersionComeFromTheInstalledPlatform() {
        let base = Platform.current
        let platform = WindowsPlatform(FakeOwner())
        #if os(Windows)
        XCTAssertTrue(platform.userVerification is WindowsUserVerification)
        XCTAssertEqual(platform.biometricsAvailable, platform.userVerification.biometry.isAvailable)
        XCTAssertTrue(platform.filePreviews is HostFilePreviews)
        XCTAssertTrue(platform.screenSharing is HostScreenShare && !platform.screens.captureAvailable)
        #else
        XCTAssertTrue(platform.userVerification === base.userVerification)
        XCTAssertEqual(platform.biometricsAvailable, base.biometricsAvailable)
        XCTAssertTrue(platform.filePreviews === base.filePreviews)
        #endif
        XCTAssertTrue(platform.mapSnapshots === base.mapSnapshots)
        XCTAssertTrue(platform.formulaFonts === base.formulaFonts)
        XCTAssertEqual(platform.makeMediaPlayer() == nil, base.makeMediaPlayer() == nil)
        XCTAssertEqual(platform.distanceString(meters: 1_500), base.distanceString(meters: 1_500))
        let sound = PlatformAACEncoderConfiguration(outputSampleRate: 48_000, outputChannels: 2, bitRate: 128_000)
        XCTAssertEqual(platform.makeAACEncoder(sound) == nil, base.makeAACEncoder(sound) == nil)
        let video = PlatformH264EncoderConfiguration(width: 320, height: 240, frameRate: 30, keyFrameInterval: 30, bitRate: 500_000, timescale: 600)
        XCTAssertEqual(platform.makeH264Encoder(video) == nil, base.makeH264Encoder(video) == nil)
    }

    #if os(Windows)
    func testTheWindowKeepsTheServicesOfTheProgram() {
        let saved = Platform.current, audio = HeadlessAudio()
        defer { Platform.install(saved) }
        let program = Platform.headless(audio: audio)
        Platform.install(program)
        let helper = IsolatedHelper(name: "helper", operations: [.echo])
        for _ in 0 ..< 2 {
            WindowsPlatform.install()
            XCTAssertTrue((Platform.current as? WindowsPlatform)?.base === program)
            XCTAssertTrue(Platform.current.audio === audio)
            XCTAssertFalse(Platform.current.isolatedService(helper) === program.isolatedService(helper))
        }
    }
    #endif

    func testIdleTimeComesFromTheReadings() {
        let input = WindowsPlatform(FakeOwner(), idle: { 90 }).input
        XCTAssertEqual(input.idleTime, 90)
        XCTAssertEqual(input.interactionIdleTime, 90)
    }
}
#endif
