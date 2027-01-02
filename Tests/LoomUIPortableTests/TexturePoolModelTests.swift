import XCTest
@testable import LoomUI

final class TexturePoolModelTests: XCTestCase {
    private let tile = LoomTexturePoolModel<String>.cost(width: 10, height: 10)

    private func pool(tiles: Int, idle: Int) -> LoomTexturePoolModel<String> {
        LoomTexturePoolModel(byteLimit: tiles * tile, idleLimit: idle * tile)
    }

    func testOnlyTheSameSizeIsReused() {
        let pool = pool(tiles: 4, idle: 4)
        XCTAssertEqual(pool.acquire(width: 10, height: 10) { "a" }, "a")
        pool.release([("a", 10, 10)])
        XCTAssertEqual(pool.acquire(width: 20, height: 5) { "b" }, "b")
        XCTAssertEqual(pool.idleCount, 1)
        XCTAssertEqual(pool.acquire(width: 10, height: 10) { "c" }, "a")
        XCTAssertEqual(pool.created, 2)
        XCTAssertEqual(pool.bytes, 2 * tile)
    }

    func testTheOldestIdleTexturesMakeRoomForANewSize() {
        let pool = pool(tiles: 3, idle: 3)
        for name in ["a", "b", "c"] { _ = pool.acquire(width: 10, height: 10) { name } }
        XCTAssertNil(pool.acquire(width: 10, height: 10) { "d" })
        pool.release([("a", 10, 10), ("b", 10, 10)])
        XCTAssertEqual(pool.acquire(width: 20, height: 5) { "wide" }, "wide")
        XCTAssertEqual(pool.bytes, 3 * tile)
        XCTAssertEqual(pool.acquire(width: 10, height: 10) { "new" }, "b")
    }

    func testTheIdleLimitDropsTheOldestTextures() {
        let pool = pool(tiles: 8, idle: 2)
        for name in ["a", "b", "c", "d"] { _ = pool.acquire(width: 10, height: 10) { name } }
        pool.release([("a", 10, 10), ("b", 10, 10), ("c", 10, 10)])
        XCTAssertEqual(pool.idleCount, 2)
        XCTAssertEqual(pool.bytes, 3 * tile)
        XCTAssertEqual(pool.acquire(width: 10, height: 10) { "new" }, "b")
    }

    func testAFailedOrRejectedTextureCostsNothing() {
        let pool = pool(tiles: 2, idle: 2)
        XCTAssertNil(pool.acquire(width: 10, height: 10) { nil })
        XCTAssertNil(pool.acquire(width: 0, height: 4) { "empty" })
        XCTAssertNil(pool.acquire(width: 4, height: 8193) { "tall" })
        XCTAssertNil(pool.acquire(width: 30, height: 10) { "large" })
        XCTAssertEqual(pool.bytes, 0)
        XCTAssertEqual(pool.created, 0)
    }

    func testDrainKeepsTheBytesOfTexturesInUse() {
        let pool = pool(tiles: 4, idle: 4)
        _ = pool.acquire(width: 10, height: 10) { "a" }
        _ = pool.acquire(width: 10, height: 10) { "b" }
        pool.release([("a", 10, 10)])
        pool.drain()
        XCTAssertEqual(pool.idleCount, 0)
        XCTAssertEqual(pool.bytes, tile)
        pool.release([("b", 10, 10)])
        pool.drain()
        XCTAssertEqual(pool.bytes, 0)
    }
}
