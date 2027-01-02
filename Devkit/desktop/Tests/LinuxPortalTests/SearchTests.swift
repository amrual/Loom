import CLoomHost
import Foundation
@testable import LinuxPortal
import HostInput
import PlatformServices
import XCTest

final class SearchTests: XCTestCase {
    func testSearchOnPrivateBus() throws {
        guard let driver = ProcessInfo.processInfo.environment["LOOM_SEARCH_SMOKE"] else { throw XCTSkip("LOOM_SEARCH_SMOKE is not set") }
        let base = Platform.current
        defer { Platform.install(base) }
        LinuxPlatform.install()
        let application = Platform.current.application, media = Platform.current.mediaControls
        let fallback = Platform.current.searchIndex
        XCTAssertFalse(fallback is HostSearchBus)
        LinuxPlatform.install(searchProvider: (busName: "org.example.Occupied", objectPath: "/org/example/Search"))
        weak var replaced = Platform.current.searchIndex
        let endpoint = (busName: "org.example.Search", objectPath: "/org/example/Search")
        LinuxPlatform.install(searchProvider: endpoint)
        XCTAssertNil(replaced)
        weak var published = Platform.current.searchIndex
        try exercise(driver, index: Platform.current.searchIndex)
        published?.onRequest = { [observation = PlatformBlockObservation(Self.checkIndexAccess)] _ in observation.cancel() }
        LinuxPlatform.install()
        XCTAssertNil(published)
        XCTAssertTrue(Platform.current.searchIndex === fallback)
        try drive(driver, "disabled")

        LinuxPlatform.install(searchProvider: endpoint)
        try drive(driver, "empty")
        LinuxPlatform.install()
        try drive(driver, "disabled")
        XCTAssertTrue(Platform.current.application === application)
        XCTAssertTrue(Platform.current.mediaControls === media)
    }

    private final class CountingIcon: PlatformImageStorage {
        var reads = 0
        func pixels() -> PlatformPixels? {
            reads += 1
            return PlatformPixels(premultipliedRGBA: Data([1, 2, 3, 255]))
        }
    }

    private static func checkIndexAccess() {
        let read = DispatchSemaphore(value: 0)
        DispatchQueue.global().async {
            _ = Platform.current.searchIndex
            read.signal()
        }
        XCTAssertEqual(read.wait(timeout: .now() + 2), .success)
    }

    private func exercise(_ driver: String, index: PlatformSearchIndex) throws {
        let image = try XCTUnwrap(PlatformImage(width: 1, height: 1, pixels: PlatformPixels(premultipliedRGBA: Data([1, 2, 3, 255]))))
        let publisher = PlatformSearchPublisher(index: index)
        publisher.hide([])
        publisher.show([
            PlatformSearchEntry(id: "1", title: "Alice", detail: "Friend", thumbnail: image, kind: "Contact"),
            PlatformSearchEntry(id: "2", title: "Bob", detail: String(repeating: "b", count: 5000), kind: "Contact"),
            PlatformSearchEntry(id: "1\0hidden", title: "Alice", detail: "", kind: "Contact"),
            PlatformSearchEntry(id: String(repeating: "x", count: 1025), title: "Alice", detail: "", kind: "Contact"),
        ])
        let p3 = try XCTUnwrap(PlatformImage(width: 2, height: 1, pixels: PlatformPixels(premultipliedRGBA: Data([70, 130, 196, 255, 36, 72, 108, 144]), colorSpace: .displayP3)))
        let horizontal = try XCTUnwrap(PlatformImage(width: 2, height: 1, pixels: PlatformPixels(premultipliedRGBA: Data([255, 0, 0, 255, 0, 0, 255, 255]))))
        let vertical = PlatformImage(width: 1, height: 2, storage: horizontal.storage)
        let large = try XCTUnwrap(PlatformImage(width: 256, height: 128, pixels: PlatformPixels(premultipliedRGBA: Data(repeating: 255, count: 256 * 128 * 4))))
        let rgba = try XCTUnwrap(PlatformImage(width: 3, height: 1, pixels: PlatformPixels(premultipliedRGBA: Data([255, 0, 0, 255, 64, 32, 0, 128, 0, 0, 0, 0]))))
        let counted = CountingIcon()
        let countedImage = PlatformImage(width: 1, height: 1, storage: counted)
        index.update([("thumb-p3", p3), ("thumb-h", horizontal), ("thumb-v", vertical), ("thumb-large", large), ("thumb-rgba", rgba),
                      ("thumb-count-a", countedImage), ("thumb-count-b", countedImage)].map {
            PlatformSearchEntry(id: $0.0, title: "Thumbnail", detail: "", thumbnail: $0.1, kind: "Contact")
        })
        XCTAssertEqual(counted.reads, 1)
        let delivered = DispatchSemaphore(value: 0)
        var requests: [PlatformSearchRequest] = []
        index.onRequest = { request in
            XCTAssertTrue(Thread.isMainThread)
            requests.append(request)
            if requests.count == 1 { publisher.hide(["1"]) }
            if requests.count >= 3 { delivered.signal() }
        }
        defer { index.onRequest = nil }

        loom_host_attend { _ = RunLoop.main.run(mode: .default, before: .distantPast) }
        Thread.detachNewThread {
            defer { HostMainQueue.async { Platform.current.application.terminate() } }
            do {
                try self.drive(driver, "search")
                guard delivered.wait(timeout: .now() + 5) == .success else { return XCTFail("Missing search requests") }
                HostMainQueue.async {
                    XCTAssertTrue(Thread.isMainThread)
                    do { try self.drive(driver, "stale") } catch { XCTFail(String(describing: error)) }
                    Platform.current.searchIndex.remove(ids: ["2"])
                }
                XCTAssertEqual(delivered.wait(timeout: .now() + 20), .success)
            } catch { XCTFail(String(describing: error)) }
        }
        XCTAssertTrue(LinuxPlatform.run {
            loom_host_run("Loom search", 480, 320, "")
        })
        XCTAssertEqual(counted.reads, 1, "queries must not read the thumbnail again")
        XCTAssertEqual(requests, [.open(id: "1", terms: ["ali", "fr"]), .search(terms: ["alice"]), .search(terms: ["work", "group"]),
                                  .search(terms: ["bob"])])
    }

    private func drive(_ driver: String, _ step: String) throws {
        let finished = DispatchSemaphore(value: 0)
        let process = Process()
        process.terminationHandler = { _ in finished.signal() }
        process.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
        process.arguments = ["-B", driver, step]
        try process.run()
        guard finished.wait(timeout: .now() + 15) == .success else {
            process.terminate()
            return XCTFail("Timed out running \(step)")
        }
        XCTAssertEqual(process.terminationStatus, 0)
    }
}
