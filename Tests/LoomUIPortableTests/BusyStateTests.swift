import LoomCompiler
import XCTest
@testable import LoomCore
@testable import LoomUI

final class BusyStateTests: XCTestCase {
    func testHiddenBranchesDoNotCountAsBusy() throws {
        let doc = try LoomCompiler.compile("""
        state hide = false
        state sibling = false
        VStack {
            VStack { Rect().busy(true) }.hidden(hide)
            Rect().busy(sibling)
        }
        """)
        let runtime = LoomRustSession(document: doc)
        _ = runtime.flush()
        func isBusy() -> Bool { runtime.handle?.motion.map { $0.flags & 2 != 0 } == true }
        XCTAssertTrue(isBusy())
        runtime.set("hide", .bool(true)); _ = runtime.flush()
        XCTAssertFalse(isBusy())
        runtime.set("sibling", .bool(true)); _ = runtime.flush()
        XCTAssertTrue(isBusy())
    }

    func testOnlyFirstHoldAndLastReleaseChangeActivity() {
        var states: [Bool] = []
        let spinner = LoomSpinnerBinding { states.append($0) }
        let first = spinner.holdToken()
        let second = spinner.holdToken()
        first()
        first()
        XCTAssertTrue(spinner.isActive)
        XCTAssertEqual(states, [true])
        second()
        XCTAssertFalse(spinner.isActive)
        XCTAssertEqual(states, [true, false])
    }

    func testCancellationRegisteredDuringCancelWaitsForNextCall() {
        let spinner = LoomSpinnerBinding { _ in }
        var events: [Int] = []
        spinner.bindCancel {
            events.append(1)
            spinner.bindCancel { events.append(3) }
        }
        spinner.bindCancel { events.append(2) }
        spinner.cancel()
        XCTAssertEqual(events, [1, 2])
        spinner.cancel()
        spinner.cancel()
        XCTAssertEqual(events, [1, 2, 3])
    }

    func testThrowingNestedOperationRestoresPreviousBinding() {
        enum Failure: Error { case expected }
        let outer = LoomSpinnerBinding { _ in }
        let previous = LoomSpinnerBinding.current
        LoomSpinnerBinding.during(outer) {
            do {
                try LoomSpinnerBinding.during(nil) {
                    XCTAssertNil(LoomSpinnerBinding.current)
                    throw Failure.expected
                }
            } catch {
                XCTAssertTrue(LoomSpinnerBinding.current === outer)
            }
        }
        XCTAssertTrue(LoomSpinnerBinding.current === previous)
    }
}
