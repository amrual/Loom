import Foundation
@testable import LoomUI
import XCTest

final class ScopedImageCacheModelTests: XCTestCase {
    private func policy(count: Int = 2, bytes: Int = 100, volatileBytes: Int? = nil, idle: TimeInterval = 60, grace: TimeInterval = 15, volatileAfter: TimeInterval = 30, interval: TimeInterval = 5) -> LoomScopedImagePolicy {
        LoomScopedImagePolicy(countLimit: count, byteLimit: bytes, volatileByteLimit: volatileBytes, idleTimeout: idle, closedScopeGrace: grace, volatileAfter: volatileAfter, sweepInterval: interval)
    }

    func testTheVolatileLimitDefaultsToFourTimesTheByteLimitWithoutOverflow() {
        XCTAssertEqual(policy(bytes: 100).volatileByteLimit, 400)
        XCTAssertEqual(policy(bytes: 0).volatileByteLimit, 0)
        XCTAssertEqual(policy(bytes: Int.max).volatileByteLimit, Int.max)
        XCTAssertEqual(policy(bytes: Int.max / 4).volatileByteLimit, Int.max / 4 * 4)
        XCTAssertEqual(policy(bytes: 100, volatileBytes: 7).volatileByteLimit, 7)
    }

    func testLimitsAreExclusiveAndSeparateForResidentAndParkedEntries() {
        let limits = policy()
        XCTAssertFalse(limits.isOverLimit(residentCount: 2, residentCost: 100, volatileCost: 400))
        XCTAssertTrue(limits.isOverLimit(residentCount: 3, residentCost: 0, volatileCost: 0))
        XCTAssertTrue(limits.isOverLimit(residentCount: 0, residentCost: 101, volatileCost: 0))
        XCTAssertTrue(limits.isOverLimit(residentCount: 0, residentCost: 0, volatileCost: 401))
        XCTAssertTrue(limits.isEvictable(resident: true, residentCount: 3, residentCost: 0, volatileCost: 0))
        XCTAssertFalse(limits.isEvictable(resident: false, residentCount: 3, residentCost: 101, volatileCost: 400))
        XCTAssertFalse(limits.isEvictable(resident: true, residentCount: 2, residentCost: 100, volatileCost: 401))
        XCTAssertTrue(limits.isEvictable(resident: false, residentCount: 0, residentCost: 0, volatileCost: 401))
        XCTAssertTrue(policy(count: 0, bytes: 0).isOverLimit(residentCount: 1, residentCost: 0, volatileCost: 0))
        XCTAssertFalse(policy(count: Int.max, bytes: Int.max).isOverLimit(residentCount: Int.max, residentCost: Int.max, volatileCost: Int.max))
    }

    func testOrphanedEntriesGoFirstThenTheLeastRecentlyUsed() {
        XCTAssertTrue(LoomScopedImagePolicy.evicts(orphaned: true, lastUsed: 9, before: false, 1))
        XCTAssertFalse(LoomScopedImagePolicy.evicts(orphaned: false, lastUsed: 1, before: true, 9))
        XCTAssertTrue(LoomScopedImagePolicy.evicts(orphaned: false, lastUsed: 1, before: false, 2))
        XCTAssertFalse(LoomScopedImagePolicy.evicts(orphaned: true, lastUsed: 2, before: true, 2))
    }

    func testEntriesExpireWhenIdleOrWhenTheGraceOfAClosedScopeEnds() {
        let lifetimes = policy()
        XCTAssertFalse(lifetimes.hasExpired(lastUsed: 100, orphanedAt: nil, now: 159))
        XCTAssertTrue(lifetimes.hasExpired(lastUsed: 100, orphanedAt: nil, now: 160))
        XCTAssertFalse(lifetimes.hasExpired(lastUsed: 100, orphanedAt: 110, now: 124))
        XCTAssertTrue(lifetimes.hasExpired(lastUsed: 100, orphanedAt: 110, now: 125))
        XCTAssertFalse(policy(idle: .infinity, grace: .infinity).hasExpired(lastUsed: 0, orphanedAt: 0, now: 1e12))
        XCTAssertTrue(policy(idle: 0).hasExpired(lastUsed: 5, orphanedAt: nil, now: 5))
    }

    func testOnlyPlainEntriesOfAParkingCachePark() {
        XCTAssertTrue(policy().mayPark(hasSampleBuffer: false, rejected: false))
        XCTAssertFalse(policy().mayPark(hasSampleBuffer: true, rejected: false))
        XCTAssertFalse(policy().mayPark(hasSampleBuffer: false, rejected: true))
        XCTAssertFalse(policy(volatileAfter: .infinity).mayPark(hasSampleBuffer: false, rejected: false))
        XCTAssertFalse(policy().isIdleEnoughToPark(lastUsed: 100, now: 129))
        XCTAssertTrue(policy().isIdleEnoughToPark(lastUsed: 100, now: 130))
        XCTAssertFalse(policy(volatileAfter: .infinity).isIdleEnoughToPark(lastUsed: 0, now: 1e12))
    }

    func testTheNextSweepFollowsTheNearestDeadline() {
        let lifetimes = policy()
        func due(_ earliest: TimeInterval = .infinity, orphanedAt: TimeInterval? = nil, purged: Bool = false, parks: Bool = false) -> TimeInterval {
            lifetimes.earliestDue(earliest, lastUsed: 100, orphanedAt: orphanedAt, isPurged: purged, parks: parks, now: 110)
        }
        XCTAssertEqual(due(), 50)
        XCTAssertEqual(due(parks: true), 20)
        XCTAssertEqual(due(orphanedAt: 108), 13)
        XCTAssertEqual(due(3, orphanedAt: 108, parks: true), 3)
        XCTAssertEqual(due(purged: true), 0)
        XCTAssertEqual(due(-4, purged: true), 0)
        XCTAssertEqual(lifetimes.sweepDelay(due()), 50)
        XCTAssertEqual(lifetimes.sweepDelay(-4), 5)
        XCTAssertEqual(lifetimes.sweepDelay(2), 5)
        XCTAssertEqual(policy(idle: .infinity).earliestDue(.infinity, lastUsed: 0, orphanedAt: nil, isPurged: false, parks: false, now: 1), .infinity)
    }

    func testAnEntryLeavesOnlyWithItsLastScope() {
        XCTAssertEqual(policy().exit(remainingScopes: 2), .stays)
        XCTAssertEqual(policy(grace: 0).exit(remainingScopes: 1), .stays)
        XCTAssertEqual(policy().exit(remainingScopes: 0), .lingers)
        XCTAssertEqual(policy(grace: 0).exit(remainingScopes: 0), .releases)
        XCTAssertEqual(policy(grace: -1).exit(remainingScopes: 0), .releases)
        XCTAssertEqual(policy(grace: .infinity).exit(remainingScopes: 0), .lingers)
    }

    func testSmallPicturesShareARegionUntilItIsFull() {
        XCTAssertEqual(LoomImageRegions.pack([], limit: 10), [])
        XCTAssertEqual(LoomImageRegions.pack([4, 6], limit: 10), [0..<2])
        XCTAssertEqual(LoomImageRegions.pack([4, 6, 1], limit: 10), [0..<2, 2..<3])
        XCTAssertEqual(LoomImageRegions.pack([4, 7, 3, 1], limit: 10), [0..<1, 1..<3, 3..<4])
        XCTAssertEqual(LoomImageRegions.pack([20, 1, 20], limit: 10), [0..<1, 1..<2, 2..<3])
    }
}
