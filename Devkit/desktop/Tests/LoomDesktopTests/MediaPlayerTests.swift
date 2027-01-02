@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import XCTest

final class MediaPlayerTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 100, height: 80) }

    private func shot(_ body: String, steps: [String] = [], emitted: (([Value]) -> Void)? = nil) throws -> Data {
        let screen = try make(body)
        if let emitted { screen.hear { emitted($1) } }
        defer { Desktop.ahead = 0 }
        return try pictureData(screen, steps)
    }

    private func withMedia(_ body: (String, String) throws -> Void) throws {
        let id = UUID().uuidString
        defer { LoomMediaData.remove(id: id) }
        try body(id, LoomMediaData.source(id: id))
    }

    func testRegisteredLottieRendersWithoutAManifest() throws {
        try withMedia { id, source in
            let body = "ZStack { Media(\"\(source):still\").frame(width: 64, height: 48) }", missing = try shot(body)
            LoomMediaData.register(lottie(color: "#FF0000"), id: id)
            let red = try shot(body)
            XCTAssertNotEqual(red, missing)
            LoomMediaData.register(lottie(color: "#0000FF"), id: id)
            let blue = try shot(body)
            XCTAssertNotEqual(blue, missing)
            XCTAssertNotEqual(blue, red)
            LoomMediaData.remove(id: id)
            XCTAssertEqual(try shot(body), missing)
        }
    }

    func testReplacingAndRemovingRegisteredLottieInvalidatesTheOpenImage() throws {
        try withMedia { id, raw in
            let images = try Images(icons: nil, media: nil), source = try XCTUnwrap(LoomMediaSource(raw)), window = TestRenderWindow(), other = id + "-other"
            XCTAssertNil(images.registeredPicture(source))
            window.perform { for _ in 0..<100 { LoomMediaData.register(Data(), id: other) }; LoomMediaData.remove(id: other) }
            XCTAssertEqual(window.redraws, 0)
            window.perform { _ = LoomMediaData.register(lottie(color: "#FF0000"), id: id) }
            XCTAssertEqual(window.redraws, 1)
            let first = try XCTUnwrap(images.registeredPicture(source))
            XCTAssertEqual(images.registeredPicture(source)?.revision, first.revision)
            LoomMediaData.register(lottie(color: "#0000FF"), id: id)
            let second = try XCTUnwrap(images.registeredPicture(source))
            XCTAssertGreaterThan(second.revision, first.revision)
            LoomMediaData.remove(id: id)
            XCTAssertNil(images.registeredPicture(source))
        }
    }

    func testAWaitingRowPicksUpRegisteredMedia() throws {
        try withMedia { id, source in
            let size = CGSize(width: 40, height: 40), screen = try make("VStack { for i in [1] key i { ZStack { Media(\"\(source):still\").frame(width: 40, height: 40) } } }", size: size)
            let shown = try film(screen, size, 1, steps: 6) { if $0 == 3 { LoomMediaData.register(self.lottie(color: "#FF0000"), id: id) } }
            XCTAssertTrue(screen.drawsRustPage)
            XCTAssertTrue(try XCTUnwrap(TestPNG.decode(shown)).rgb(20, 20) == (255, 0, 0))
        }
    }

    func testReplacingASampledLottieUpdatesAnOpenWindow() throws {
        try withMedia { id, source in
            let body = "ZStack { Media(\"\(source):still\").sampling(\"nearest\").contentMode(\"stretch\").frame(width: 64, height: 64).onTap { emit(\"tap\", \"replace\") } }"
            let steps = ["--wait", "0.1", "--click", "50,40", "--wait", "0.1"]
            LoomMediaData.register(lottie(color: "#FF0000", frames: 1), id: id)
            let initial = try shot(body, steps: steps)
            var replacements = 0
            let replaced = try shot(body, steps: steps, emitted: { values in
                guard values.first?.text == "replace" else { return }
                replacements += 1
                LoomMediaData.register(self.lottie(color: "#0000FF", frames: 1), id: id)
            })
            let expected = try shot(body, steps: steps)
            XCTAssertEqual(replacements, 1)
            XCTAssertNotEqual(initial, expected)
            XCTAssertEqual(replaced, expected)
        }
    }

    private func lottie(color: String, frames: Int = 4) -> Data {
        Data(#"""
        {"v":"5.7.4","fr":24,"ip":0,"op":\#(frames),"w":8,"h":8,"layers":[
            {"ty":1,"ind":1,"sw":8,"sh":8,"sc":"\#(color)","ip":0,"op":\#(frames),"st":0,"sr":1,
             "ks":{"o":{"k":100},"r":{"k":0},"p":{"k":[0,0,0]},"a":{"k":[0,0,0]},"s":{"k":[100,100,100]}}}
        ]}
        """#.utf8)
    }
}
