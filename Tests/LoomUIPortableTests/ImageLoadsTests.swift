import Foundation
import LoomApp; import LoomCore
@testable import LoomUI
import XCTest

final class ImageLoadsTests: XCTestCase {
    private final class Turns {
        private let lock = NSLock()
        private var waiting: [() -> Void] = []

        func add(_ action: @escaping () -> Void) {
            lock.withLock { waiting.append(action) }
        }

        var count: Int {
            lock.withLock { waiting.count }
        }

        func run() {
            lock.lock()
            let batch = waiting
            waiting.removeAll()
            lock.unlock()
            for action in batch { action() }
        }

        func runAll() { while count > 0 { run() } }
    }

    private final class Bench {
        let turns = Turns()
        let queue = OperationQueue()
        let cache = LoomImageCache<LoomImageKey>(byteLimit: 1 << 20, countLimit: 64)
        let deliveries: LoomImageDeliveries
        var loads: LoomImageLoads!
        var commits = 0
        var starts: [String] = []
        var stops: [String] = []
        var senders: [String: LoomImageLoads.Deliver] = [:]
        var rendered: [Int] = []

        init(render: LoomImageLoads.Render? = nil) {
            queue.maxConcurrentOperationCount = 1
            var committed: () -> Void = {}
            deliveries = LoomImageDeliveries(limit: 12, schedule: turns.add, commit: { committed(); $0() })
            loads = LoomImageLoads(cache: cache, queue: queue, deliveries: deliveries, schedule: turns.add)
            committed = { [unowned self] in commits += 1 }
            loads.register(.init(prefix: "photo:", start: { [unowned self] key, deliver in
                starts.append(key.name)
                senders[key.name] = deliver
                return { [unowned self] in stops.append(key.name) }
            }, render: render ?? { [unowned self] image, _ in
                rendered.append(image.width)
                return image
            }))
        }

        func load(_ name: String, side: CGFloat = 20, options: LoomImageOptions = LoomImageOptions(), update: @escaping LoomImageLoads.Update = { _, _ in }) -> LoomImageRequest? {
            loads.load(LoomImageKey(name: name, size: CGSize(width: side, height: side), scale: 2, options: options), update: update)
        }

        func settle() {
            queue.isSuspended = false
            queue.waitUntilAllOperationsAreFinished()
            turns.runAll()
        }
    }

    private func image(_ width: Int) -> LoomPixelImage {
        #if canImport(CoreGraphics)
        return CGContext(data: nil, width: width, height: 1, bitsPerComponent: 8, bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!.makeImage()!
        #else
        return LoomPixelImage(width: width, height: 1, bytesPerRow: width * 4, pixels: [UInt8](repeating: 255, count: width * 4))!
        #endif
    }

    func testEqualRequestsShareOneLoadThatStopsWithTheLastOfThem() {
        let bench = Bench()
        let first = bench.load("photo:1"), second = bench.load("photo:1")
        let other = bench.load("photo:1", options: LoomImageOptions(radius: 4))
        XCTAssertEqual(bench.loads.active, 2)
        bench.turns.runAll()
        XCTAssertEqual(bench.starts, ["photo:1", "photo:1"])
        first?.cancel()
        XCTAssertEqual(bench.stops, [])
        second?.cancel()
        XCTAssertEqual(bench.stops, ["photo:1"])
        XCTAssertEqual(bench.loads.active, 1)
        other?.cancel()
        XCTAssertEqual(bench.loads.active, 0)
    }

    func testARequestCancelledBeforeItsTurnNeverStarts() {
        let bench = Bench()
        bench.load("photo:1")?.cancel()
        let kept = [bench.load("photo:3"), bench.load("photo:2")]
        bench.turns.runAll()
        XCTAssertEqual(bench.starts, ["photo:3", "photo:2"])
        kept.forEach { $0?.cancel() }
    }

    func testUnknownNamesAreNotLoaded() {
        let bench = Bench()
        XCTAssertFalse(bench.loads.handles("video:1"))
        XCTAssertTrue(bench.loads.handles("photo:1"))
        XCTAssertNil(bench.load("video:1"))
        XCTAssertEqual(bench.loads.active, 0)
    }

    func testTheFirstMatchingLoaderWins() {
        let bench = Bench()
        var second = 0
        bench.loads.register(.init(prefix: "photo:1", start: { _, _ in second += 1; return nil }, render: { image, _ in image }))
        let request = bench.load("photo:1")
        bench.turns.runAll()
        XCTAssertEqual(bench.starts, ["photo:1"])
        XCTAssertEqual(second, 0)
        request?.cancel()
    }

    func testStagesReachTheRequestAndTheFinalImageIsKept() {
        let bench = Bench()
        var updates: [(Int?, Bool)] = []
        let request = bench.load("photo:1") { updates.append(($0?.width, $1)) }
        bench.turns.runAll()
        bench.senders["photo:1"]?(image(3), false)
        bench.settle()
        let late = bench.load("photo:1") { updates.append(($0?.width.advanced(by: 100), $1)) }
        XCTAssertEqual(updates.map(\.0), [3, 103])
        bench.senders["photo:1"]?(image(9), true)
        bench.settle()
        XCTAssertEqual(updates.map(\.0), [3, 103, 9, 109])
        XCTAssertEqual(updates.map(\.1), [false, false, true, true])
        XCTAssertEqual(bench.loads.active, 0)
        XCTAssertNil(bench.load("photo:1") { updates.append(($0?.width, $1)) })
        XCTAssertEqual(updates.last?.0, 9)
        XCTAssertEqual(updates.last?.1, false)
        XCTAssertEqual(bench.cache.previewBytes, 0)
        request?.cancel()
        late?.cancel()
        XCTAssertEqual(bench.stops, [])
    }

    func testAskingForAReadyImageStartsNoLoad() {
        let bench = Bench()
        func isReady(_ side: CGFloat = 20) -> Bool {
            bench.loads.hasReadyImage(LoomImageKey(name: "photo:a", size: CGSize(width: side, height: side), scale: 2, options: LoomImageOptions()))
        }
        XCTAssertFalse(isReady())
        bench.settle()
        XCTAssertEqual(bench.starts, [])
        let request = bench.load("photo:a")
        bench.settle()
        XCTAssertFalse(isReady(), "a load that runs is not ready")
        bench.senders["photo:a"]?(image(1), false)
        bench.settle()
        XCTAssertTrue(isReady(), "a small preview is ready")
        bench.senders["photo:a"]?(image(2), true)
        bench.settle()
        XCTAssertTrue(isReady())
        XCTAssertFalse(isReady(30), "another size")
        XCTAssertEqual(bench.starts, ["photo:a"])
        withExtendedLifetime(request) {}
    }

    func testStagesThatWaitForAWorkerAreReplacedByTheNewest() {
        let bench = Bench(), names = (0 ..< 50).map { "photo:\($0)" }
        bench.queue.isSuspended = true
        var widths: [Int?] = []
        let requests = names.map { bench.load($0) { image, _ in widths.append(image?.width) } }
        bench.turns.runAll()
        for (width, final) in [(1, false), (2, false), (3, true), (4, false), (5, true)] {
            for name in names { bench.senders[name]?(image(width), final) }
        }
        bench.settle()
        XCTAssertEqual(bench.rendered, Array(repeating: 3, count: 50))
        XCTAssertEqual(widths, Array(repeating: 3, count: 50))
        requests.forEach { $0?.cancel() }
    }

    func testAStageThatComesWhileAnotherIsDrawnIsNotLost() {
        var bench: Bench!, drawn: [Int] = []
        bench = Bench { [unowned self] image, _ in
            drawn.append(image.width)
            if image.width == 1 { for width in 2 ... 4 { bench.senders["photo:1"]?(self.image(width), width > 2) } }
            return image
        }
        let request = bench.load("photo:1")
        bench.turns.runAll()
        bench.senders["photo:1"]?(image(1), false)
        bench.settle()
        XCTAssertEqual(drawn, [1, 3])
        request?.cancel()
    }

    func testANewerDrawnStageKeepsThePlaceOfTheOneItReplaces() {
        let bench = Bench()
        var updates: [String] = []
        let requests = ["photo:1", "photo:2"].map { name in
            bench.load(name) { image, _ in updates.append("\(name) \(image?.width ?? 0)") }
        }
        bench.turns.runAll()
        for (name, width, final) in [("photo:1", 1, false), ("photo:2", 5, false), ("photo:1", 2, false), ("photo:1", 3, true)] {
            bench.senders[name]?(image(width), final)
            bench.queue.waitUntilAllOperationsAreFinished()
        }
        XCTAssertEqual(bench.rendered, [1, 5, 2, 3])
        XCTAssertEqual(bench.turns.count, 1)
        bench.turns.runAll()
        XCTAssertEqual(updates, ["photo:1 3", "photo:2 5"])
        XCTAssertEqual(bench.commits, 1)
        requests.forEach { $0?.cancel() }
    }

    func testABusyMainThreadGetsOneDeliveryForEachPicture() {
        let bench = Bench(), names = (0 ..< 12).map { "photo:\($0)" }
        var widths: [Int?] = []
        let requests = names.map { bench.load($0) { image, _ in widths.append(image?.width) } }
        bench.turns.runAll()
        for stage in 1 ... 3 {
            for name in names { bench.senders[name]?(image(stage), stage == 3) }
            bench.queue.waitUntilAllOperationsAreFinished()
        }
        XCTAssertEqual(bench.rendered.count, 36)
        bench.turns.run()
        XCTAssertEqual(widths, Array(repeating: 3, count: 12))
        XCTAssertEqual(bench.turns.count, 0)
        requests.forEach { $0?.cancel() }
    }

    func testASlowEarlierStageDoesNotReplaceALaterOne() {
        let started = DispatchSemaphore(value: 0), gate = DispatchSemaphore(value: 0)
        let bench = Bench { image, _ in
            if image.width == 1 { started.signal(); gate.wait() }
            return image
        }
        bench.queue.maxConcurrentOperationCount = 2
        var widths: [Int?] = []
        let request = bench.load("photo:1") { image, _ in widths.append(image?.width) }
        bench.turns.runAll()
        bench.senders["photo:1"]?(image(1), false)
        started.wait()
        bench.senders["photo:1"]?(image(2), false)
        while bench.turns.count == 0 { Thread.sleep(forTimeInterval: 0.001) }
        gate.signal()
        bench.settle()
        XCTAssertEqual(widths, [2])
        request?.cancel()
    }

    func testAFailureIsReportedAndTheNextRequestTriesAgain() {
        let bench = Bench()
        var updates: [Int?] = []
        for _ in 0 ..< 2 {
            let request = bench.load("photo:1") { image, _ in updates.append(image?.width) }
            bench.turns.runAll()
            bench.senders["photo:1"]?(nil, false)
            bench.settle()
            bench.senders["photo:1"]?(nil, true)
            bench.settle()
            request?.cancel()
        }
        XCTAssertEqual(updates, [nil, nil])
        XCTAssertEqual(bench.starts.count, 2)
        XCTAssertEqual(bench.stops, [])
    }

    func testAStageThatCannotBeRenderedIsSkippedButAFinalOneFails() {
        let bench = Bench(render: { _, _ in nil })
        var updates: [Int?] = []
        let request = bench.load("photo:1") { image, _ in updates.append(image?.width) }
        bench.turns.runAll()
        bench.senders["photo:1"]?(image(1), false)
        bench.settle()
        XCTAssertEqual(updates, [])
        bench.senders["photo:1"]?(image(1), true)
        bench.settle()
        XCTAssertEqual(updates, [nil])
        request?.cancel()
    }

    func testARequestCancelledByAnEarlierUpdateIsNotUpdated() {
        for final in [false, true] {
            let bench = Bench()
            var second: LoomImageRequest?
            var order: [String] = []
            let first = bench.load("photo:1") { _, _ in
                order.append("first")
                second?.cancel()
            }
            second = bench.load("photo:1") { _, _ in order.append("second") }
            let third = bench.load("photo:1") { _, _ in order.append("third") }
            bench.turns.runAll()
            bench.senders["photo:1"]?(image(1), final)
            bench.settle()
            XCTAssertEqual(order, ["first", "third"])
            XCTAssertEqual(bench.loads.active, final ? 0 : 1)
            first?.cancel()
            third?.cancel()
        }
    }

    func testNothingArrivesAfterCancelling() {
        let bench = Bench()
        var updates = 0
        let request = bench.load("photo:1") { _, _ in updates += 1 }
        bench.turns.runAll()
        bench.senders["photo:1"]?(image(1), false)
        bench.queue.waitUntilAllOperationsAreFinished()
        XCTAssertEqual(bench.turns.count, 1)
        request?.cancel()
        bench.senders["photo:1"]?(image(1), true)
        bench.settle()
        XCTAssertEqual(updates, 0)
        XCTAssertEqual(bench.rendered, [1])
        XCTAssertEqual(bench.stops, ["photo:1"])
    }

    func testALoaderThatIsCancelledWhileItStartsIsStopped() {
        let bench = Bench()
        var request: LoomImageRequest?
        var stops = 0
        bench.loads.register(.init(prefix: "own:", start: { _, _ in
            request?.cancel()
            return { stops += 1 }
        }, render: { image, _ in image }))
        request = bench.load("own:1")
        bench.turns.runAll()
        XCTAssertEqual(stops, 1)
        XCTAssertEqual(bench.loads.active, 0)
    }

    func testFinishedLoadsLeaveThePartialStoreToOtherStages() {
        let bench = Bench()
        let staged = bench.load("photo:0")
        bench.turns.runAll()
        bench.senders["photo:0"]?(image(5), false)
        bench.settle()
        for index in 1 ... 80 {
            let request = bench.load("photo:\(index)")
            bench.turns.runAll()
            bench.senders["photo:\(index)"]?(image(1), true)
            bench.settle()
            request?.cancel()
        }
        XCTAssertEqual(bench.cache.previewCount, 1)
        staged?.cancel()
        var shown: Int?
        let again = bench.load("photo:0") { image, _ in shown = image?.width }
        XCTAssertEqual(shown, 5)
        again?.cancel()
    }

    func testExpiredPreviewDoesNotEvictANewerRequestForTheSameKey() {
        let cache = LoomImageCache<Int>(byteLimit: 1024, countLimit: 8)
        cache.stage(1, image(1))
        cache.stage(1, nil)
        cache.stage(1, image(2))
        cache.stage(2, image(3))
        XCTAssertEqual(cache.delivery(1)?.image.width, 2)
        cache.stage(3, image(4))
        XCTAssertNil(cache.delivery(1))
    }

    func testDeliveriesComeInOrderTwelveATurn() {
        let turns = Turns()
        var commits = 0, order: [Int] = []
        let deliveries = LoomImageDeliveries(limit: 12, schedule: turns.add, commit: { commits += 1; $0() })
        for index in 0 ..< 30 { deliveries.add { order.append(index) } }
        for (turn, count) in [12, 24, 30].enumerated() {
            XCTAssertEqual(turns.count, 1)
            turns.run()
            XCTAssertEqual(order, Array(0 ..< count))
            XCTAssertEqual(commits, turn + 1)
        }
        XCTAssertEqual(turns.count, 0)
    }

    func testActionsAddedTogetherRunInOneCommit() {
        let turns = Turns()
        var commits = 0, order: [Int] = []
        let batch = LoomImageDeliveries(limit: .max, schedule: turns.add, commit: { commits += 1; $0() })
        for index in 0 ..< 20 { batch.add { order.append(index); if index == 0 { batch.add { order.append(99) } } } }
        XCTAssertEqual(turns.count, 1)
        turns.run()
        XCTAssertEqual(order, Array(0 ..< 20))
        XCTAssertEqual(commits, 1)
        turns.run()
        XCTAssertEqual(order.last, 99)
        XCTAssertEqual(commits, 2)
    }

    func testDroppingTheLoadsStopsEveryLoader() {
        let bench = Bench()
        weak var released: LoomImageLoads?
        let requests = [bench.load("photo:1"), bench.load("photo:2")]
        bench.turns.runAll()
        released = bench.loads
        bench.loads = nil
        XCTAssertNil(released)
        XCTAssertEqual(bench.stops.sorted(), ["photo:1", "photo:2"])
        requests.forEach { $0?.cancel() }
        XCTAssertEqual(bench.stops.count, 2)
    }
}
