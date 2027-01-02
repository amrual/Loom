#if os(Windows) && LOOM_PLATFORM_SERVICES
import Foundation
import PlatformServices
import XCTest
@testable import WindowsClipboard

final class FilmTests: XCTestCase {
    private var folder = URL(fileURLWithPath: "/")

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("loom-films-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws { try FileManager.default.removeItem(at: folder) }

    private func frame(_ index: Int) throws -> PlatformVideoFrame {
        let luma = [UInt8](repeating: UInt8(40 + index / 3 * 10), count: 320 * 240), chroma = [UInt8](repeating: 128, count: 320 * 240 / 2)
        return try XCTUnwrap(PlatformVideoFrame(width: 320, height: 240, planes: luma + chroma))
    }

    private func finish(_ writer: PlatformMovieWriter, at index: Int) throws -> Bool {
        let done = expectation(description: "finished")
        var result = false
        writer.finish(at: try XCTUnwrap(PlatformVideoTime(ticks: Int64(index), timescale: 30))) {
            result = $0
            done.fulfill()
        }
        wait(for: [done], timeout: 60)
        return result
    }

    private func film(_ name: String, frames: Int) throws -> URL {
        let url = folder.appendingPathComponent(name), writer = try XCTUnwrap(HostMovieWriter(url, PlatformMovieFormat(try frame(0), soundRate: 48_000)))
        for index in 0 ..< frames {
            let time = try XCTUnwrap(PlatformVideoTime(ticks: Int64(index), timescale: 30))
            XCTAssertEqual(writer.append(try frame(index), at: time), .written)
            XCTAssertEqual(writer.append(try frame(index), at: time), .failed)
            XCTAssertEqual(writer.append(sound: [UInt8](repeating: 0, count: 3_200)), .written)
        }
        XCTAssertTrue(try finish(writer, at: frames))
        return url
    }

    private func join(_ parts: [URL], _ range: Range<Double>?, to output: URL) -> Double? {
        let done = expectation(description: output.lastPathComponent)
        var seconds: Double?
        let joining = HostMovieJoin.start(parts.map(\.path), range: range, to: output.path) {
            seconds = $0
            done.fulfill()
        }
        wait(for: [done], timeout: 60)
        joining.cancel()
        return seconds
    }

    func testFilmsAreWrittenAndJoined() throws {
        let part = try film("part.mp4", frames: 30), whole = folder.appendingPathComponent("whole.mp4")
        XCTAssertEqual(try XCTUnwrap(join([part, part], 0.5 ..< 2, to: whole)), 1.5, accuracy: 0.05)
    }

    func testWhatFailsAnswersOnceAndLeavesNoFile() throws {
        let url = folder.appendingPathComponent("none.mp4"), text = folder.appendingPathComponent("text.mp4"), web = try XCTUnwrap(URL(string: "https://example.com/a.mp4"))
        let format = PlatformMovieFormat(try frame(0)), writer = try XCTUnwrap(HostMovieWriter(url, format))
        writer.cancel()
        XCTAssertFalse(try finish(writer, at: 1))
        try Data("no film".utf8).write(to: text)
        XCTAssertNil(join([text], nil, to: url))
        XCTAssertNil(join(["a\nb", "a\0b"].map(folder.appendingPathComponent), nil, to: url))
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path))
        XCTAssertNil(HostMovieWriter(web, format))
    }

    func testThePlatformRecordsStories() throws {
        let platform = WindowsPlatform(FakeOwner()), queue = DispatchQueue(label: "film-tests")
        let first = try XCTUnwrap(platform.makeStoryCamera()), second = try XCTUnwrap(platform.makeStoryCamera())
        XCTAssertFalse(first.previewLayer === second.previewLayer)
        XCTAssertFalse(try XCTUnwrap(platform.cameraVideoRecorder(queue: queue)).hasVideoConnection)
        let round = try XCTUnwrap(platform.videoMessageMovies).capture(videoKilobits: 1000, audioKilobits: 64, on: queue, decoration: { nil }, notify: { _ in })
        XCTAssertFalse(round.preview === first.previewLayer)
    }
}
#endif
