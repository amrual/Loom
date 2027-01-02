#if os(Windows) && LOOM_PLATFORM_SERVICES
import CLoomHost
import Foundation
import PlatformServices
import WinSDK
import XCTest
@testable import WindowsClipboard

final class KeyboardTests: XCTestCase {
    func testThePlatformNamesTheLanguages() throws {
        let saved = Platform.current
        defer { Platform.install(saved) }
        WindowsPlatform.install()
        let input = Platform.current.input
        let language = try XCTUnwrap(input.keyboardLanguage)
        XCTAssertTrue(input.keyboardLanguages.contains(language))
        XCTAssertEqual(input.keyboardSelectionDidChange, HostKeyboard.selectionDidChange)
    }

    func testTheWindowReportsAnotherLayout() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["LOOM_KEYBOARD_SMOKE"] == "1")
        let saved = Platform.current, previous = GetKeyboardLayout(0), title = "Loom keyboard test"
        var installed = [HKL?](repeating: nil, count: Int(GetKeyboardLayoutList(0, nil)))
        GetKeyboardLayoutList(Int32(installed.count), &installed)
        let layout = LoadKeyboardLayoutW(Array("00000419".utf16) + [0], UINT(KLF_NOTELLSHELL))
        defer {
            Platform.install(saved)
            ActivateKeyboardLayout(previous, 0)
            if !installed.contains(layout) { UnloadKeyboardLayout(layout) }
        }
        WindowsPlatform.install()
        loom_host_attend { WindowsPlatform.drain() }
        let input = Platform.current.input
        var reported: [String] = []
        let observer = NotificationCenter.default.addObserver(forName: input.keyboardSelectionDidChange, object: nil, queue: nil) { _ in
            XCTAssertTrue(Thread.isMainThread)
            reported = input.keyboardLanguages
            if input.keyboardLanguage == "ru" { loom_host_quit() }
        }
        defer { NotificationCenter.default.removeObserver(observer) }
        DispatchQueue.global().async {
            for _ in 0..<100 {
                Thread.sleep(forTimeInterval: 0.1)
                guard let window = FindWindowW(nil, Array(title.utf16) + [0]) else { continue }
                PostMessageW(window, UINT(WM_INPUTLANGCHANGEREQUEST), 0, LPARAM(Int(bitPattern: layout)))
            }
            WindowsPlatform.onMain { loom_host_quit() }
        }
        XCTAssertTrue(loom_host_run(title, 300, 200, ""))
        XCTAssertEqual(input.keyboardLanguage, "ru")
        XCTAssertTrue(reported.contains("ru"))
    }
}
#endif
