import Foundation
import XCTest
@testable import LoomCore

final class DataParsingTests: XCTestCase {
    func testZoneNamesAndOffsets() {
        XCTAssertEqual(LoomDate.zone(.null)?.secondsFromGMT(), 0)
        XCTAssertEqual(LoomDate.zone(.string("UTC"))?.secondsFromGMT(), 0)
        XCTAssertEqual(LoomDate.zone(.string("Asia/Tokyo"))?.secondsFromGMT(), 9 * 3600)
        XCTAssertNotNil(LoomDate.zone(.string("America/New_York")))
        XCTAssertNotNil(LoomDate.zone(.string("Etc/GMT+5")))
        XCTAssertNotNil(LoomDate.zone(.string("Etc/GMT-5")))
        XCTAssertNotNil(LoomDate.zone(.string("America/Argentina/Buenos_Aires")))
        XCTAssertNil(LoomDate.zone(.int(0)))
        XCTAssertNil(LoomDate.zone(.string("America/New York")))
        XCTAssertNil(LoomDate.zone(.string("No/SuchZone")))
        XCTAssertNil(LoomDate.zone(.string(String(repeating: "A", count: 65))))
        XCTAssertEqual(builtin("formatDatePattern", [0, "HH:mm", "en", "GMT+05:30"], nil), .null)
    }

    func testDateHelpersAreThreadSafeUnderConcurrentCalls() throws {
        let instant = Value.record(["seconds": .double(1_710_498_030.25)])
        func range(_ zone: String) -> [Value]? {
            builtin("dateDayRange", [instant, .string(zone)], nil).asList
        }
        let expectedNYRange = try XCTUnwrap(range("America/New_York"))
        let expectedTokyoRange = try XCTUnwrap(range("Asia/Tokyo"))
        let lock = NSLock()
        var failures: [String] = []
        func fail(_ message: String) {
            lock.lock()
            failures.append(message)
            lock.unlock()
        }
        DispatchQueue.concurrentPerform(iterations: 6) { worker in
            for _ in 0..<60 {
                if range("America/New_York") != expectedNYRange {
                    fail("ny \(worker)")
                }
                if range("Asia/Tokyo") != expectedTokyoRange {
                    fail("tokyo \(worker)")
                }
            }
        }
        XCTAssertEqual(failures, [])
    }
}
