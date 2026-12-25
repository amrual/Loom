import Foundation
import HostInput
import PlatformServices
import XCTest

#if LOOM_PLATFORM_SERVICES
final class HostObserversTests: XCTestCase {
    func testAnEventReachesEveryObserverUntilItIsCancelled() {
        var steps: [String] = []
        let observers = HostEventObservers<Int>(start: { steps.append("start") }, stop: { steps.append("stop") })
        let first = observers.add { steps.append("first \($0)") }
        let second = observers.add { steps.append("second \($0)") }
        XCTAssertEqual(observers.count, 2)
        observers.notify(1)
        first.cancel()
        observers.notify(2)
        second.cancel()
        XCTAssertEqual(observers.count, 0)
        XCTAssertEqual(steps.first, "start")
        XCTAssertEqual(steps.dropFirst().prefix(2).sorted(), ["first 1", "second 1"])
        XCTAssertEqual(Array(steps.dropFirst(3)), ["second 2", "stop"])
    }

    func testWaitingRepliesAreHandedOverOnce() {
        let replies = HostReplies<Int?>()
        var answers: [Int?] = []
        let first = replies.add { answers.append($0) }
        _ = replies.add { answers.append($0) }
        replies.answer(first, 7)
        let waiting = replies.removeAll()
        XCTAssertEqual(waiting.count, 1)
        waiting.forEach { $0(nil) }
        replies.answer(first, 8)
        XCTAssertTrue(replies.removeAll().isEmpty)
        XCTAssertEqual(answers, [7, nil])
    }
}
#endif
