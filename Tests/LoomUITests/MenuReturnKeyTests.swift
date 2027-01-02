import CLoomBridge
import AppKit
import LoomCore
import XCTest
@testable import LoomUI

final class MenuReturnKeyTests: XCTestCase {
    private func event(_ key: UInt16 = 36, _ flags: NSEvent.ModifierFlags = [], repeatKey: Bool = false, type: NSEvent.EventType = .keyDown) -> NSEvent {
        NSEvent.keyEvent(with: type, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0, context: nil, characters: key == 76 ? "\u{3}" : "\r", charactersIgnoringModifiers: key == 76 ? "\u{3}" : "\r", isARepeat: repeatKey, keyCode: key)!
    }

    func testNativeReturnLabelsPreserveExactModifiers() {
        XCTAssertEqual(LoomMenuNavigation.returnKeyEquivalent(key: "\r", modifiers: [.command, .shift]), "⇧⌘↩")
        XCTAssertEqual(LoomMenuNavigation.returnKeyEquivalent(key: "\u{3}", modifiers: [.control, .option, .shift, .command]), "⌃⌥⇧⌘⌤")
        XCTAssertEqual(LoomMenuNavigation.returnKeyEquivalent(key: "\r", modifiers: [.capsLock, .numericPad, .function]), "↩")
        XCTAssertNil(LoomMenuNavigation.returnKeyEquivalent(key: "s", modifiers: .command))
    }

    func testIrrelevantFlagsDoNotChangeThePressedReturn() {
        let press = LoomMenuStroke(event(76, [.command, .shift, .capsLock, .numericPad, .function]))
        XCTAssertEqual(LoomKeyNames.navigation(press.code), "return")
        XCTAssertTrue(press.down)
        XCTAssertEqual(LoomMenuNavigation.ReturnKey(.init(rawValue: UInt(press.modifiers))).prefix, "⇧⌘")
    }

    func testNonReturnAndKeyUpEventsAreNoReturn() {
        XCTAssertNotEqual(LoomKeyNames.navigation(LoomMenuStroke(event(1, [.command, .shift])).code), "return")
        XCTAssertFalse(LoomMenuStroke(event(36, [.command, .shift], type: .keyUp)).down)
    }

    func testLetterEquivalentsDoNotMatchWithExtraModifiers() {
        for extra in [NSEvent.ModifierFlags.shift, .option, .control] {
            XCTAssertNil(LoomMenuNavigation.keyEquivalent(for: event(8, [.command, extra])))
            XCTAssertNil(LoomMenuNavigation.keyEquivalent(for: event(1, [.command, extra])))
        }
        XCTAssertEqual(LoomMenuNavigation.keyEquivalent(for: event(8, [.command, .capsLock])), "⌘C")
    }
}
