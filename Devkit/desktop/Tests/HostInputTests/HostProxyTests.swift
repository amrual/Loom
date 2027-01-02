#if os(Linux) || os(Windows)
import Foundation
@testable import HostInput
import XCTest

final class HostProxyTests: XCTestCase {
    func testTheProxyIsToldOffTheAskingThread() throws {
        let answered = expectation(description: "answer"), url = try XCTUnwrap(URL(string: "file:///tmp/file"))
        XCTAssertEqual(HostProxy.system.resolve(for: url), .direct)
        HostProxy.system.resolve(for: url) {
            XCTAssertFalse(Thread.isMainThread)
            XCTAssertEqual($0, .direct)
            answered.fulfill()
        }
        wait(for: [answered], timeout: 5)
        for _ in 0..<2 { HostProxy.system.observeSettings {}?.cancel() }
    }
}
#endif
