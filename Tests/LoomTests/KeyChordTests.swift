import XCTest
@testable import LoomCore

final class KeyChordTests: XCTestCase {
    func testNavigationNamesAgreeWithTheirKeyCodes() throws {
        for name in ["left", "right", "up", "down", "escape", "pageUp", "pageDown", "home", "end", "return", "delete", "forwardDelete", "space"] {
            XCTAssertEqual(LoomKeyNames.navigation(try XCTUnwrap(LoomKeyChord(name)).keyCode), name)
        }
    }
}
