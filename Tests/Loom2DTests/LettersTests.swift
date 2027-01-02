import XCTest
import AppKit
@testable import Loom2D
import LoomCompiler
import LoomCore
@testable import LoomUI

final class LettersTests: Loom2DTestCase {
    func view(_ source: String, size: CGSize = CGSize(width: 360, height: 300)) throws -> LoomMacPageView {
        let doc = try LoomCompiler.compile(source)
        let v = LoomMacPageView.chrome(doc, context: .init(theme: .light, localize: { $0 }), frame: NSRect(origin: .zero, size: size))
        v.updateNow()
        return v
    }

    func bubble(_ text: String, extra: String = "", modifiers: String = "") -> String {
        """
        import p2d
        state settled = 0
        on settle() { settled += 1 }
        on jump() { p2d.jump("msg") }
        Physics(gravity: [0, 1500]) {
            VStack(alignment: .leading) {
                Text("\(text)").font(size: 15).color("#000000").padding(h: 12, v: 8)\(modifiers).letters(\(extra)).id("msg")
                    .background("#e8f0fe").cornerRadius(16)
            }.padding(20)
        }.frame(width: 360, height: 300).background("#ffffff")
        """
    }

    func pixels(_ view: LoomMacPageView) -> [UInt8] {
        CATransaction.flush()
        let size = view.bounds.size
        let ctx = CGContext(data: nil, width: Int(size.width) * 2, height: Int(size.height) * 2, bitsPerComponent: 8, bytesPerRow: Int(size.width) * 8, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
        ctx.scaleBy(x: 2, y: 2)
        view.layer!.render(in: ctx)
        return Array(UnsafeBufferPointer(start: ctx.data!.assumingMemoryBound(to: UInt8.self), count: ctx.bytesPerRow * ctx.height))
    }

    func differing(_ a: [UInt8], _ b: [UInt8], over: Int = 2) -> Int {
        XCTAssertEqual(a.count, b.count)
        var n = 0
        var i = 0
        while i + 3 < min(a.count, b.count) {
            if (0..<4).contains(where: { abs(Int(a[i + $0]) - Int(b[i + $0])) > over }) { n += 1 }
            i += 4
        }
        return n
    }

    func testNothingExistsAtRest() throws {
        let v = try view(bubble("Hello there"))
        XCTAssertFalse(try v.solver().running)
        XCTAssertEqual(try v.letters().sets, 0)
        XCTAssertEqual(try v.solver().bodies, 1, "only the walls")
    }

    func testJumpSettlesBackPixelExactAndStops() throws {
        let v = try view(bubble("Hover me and watch the letters jump"))
        let before = pixels(v)
        let restBodies = try v.solver().bodies
        XCTAssertTrue(v.handle("jump"))
        XCTAssertEqual(try v.letters().sets, 1)
        XCTAssertGreaterThan(try v.letters().bodies, 20)
        XCTAssertTrue(try v.solver().running)
        let start = Date().timeIntervalSince1970
        for i in 1...12 { _ = v.display.advance(to: start + Double(i) / 120) }
        XCTAssertGreaterThan(differing(before, pixels(v)), 50, "letters are in the air")
        var frames = 0
        while try v.solver().running && frames < 120 * 10 {
            _ = v.display.advance(to: start + Double(frames + 13) / 120)
            frames += 1
        }
        XCTAssertFalse(try v.solver().running, "frames stop once the letters are back")
        XCTAssertLessThan(frames, 120 * 7)
        XCTAssertEqual(try v.letters().sets, 0)
        XCTAssertEqual(try v.letters().bodies, 0)
        XCTAssertEqual(try v.solver().bodies, restBodies + 1, "only the static ground body the springs used stays")
        XCTAssertEqual(v.runtime.value(of: "settled")?.asDouble, 1)
        v.updateNow()
        XCTAssertEqual(differing(before, pixels(v), over: 0), 0, "0 px against the static text at rest")
    }

    func testUnsupportedTextsDoNothing() throws {
        for modifiers in [".markdown(.rich)", ".underline()", ".strikethrough()"] {
            let v = try view(bubble(modifiers == ".markdown(.rich)" ? "secret ||spoiler|| here" : "plain", modifiers: modifiers))
            XCTAssertTrue(v.handle("jump"))
            XCTAssertEqual(try v.letters().sets, 0, modifiers)
        }
    }

    func testLettersAndViewAreFreed() throws {
        weak var weakView: LoomMacPageView?
        weak var weakLetters: LoomRustSession?
        try autoreleasepool {
            let v = try view(bubble("Free me"))
            XCTAssertTrue(v.handle("jump"))
            XCTAssertEqual(try v.letters().sets, 1)
            weakLetters = v.runtime
            XCTAssertNotNil(weakLetters)
            _ = v.display.advance(to: Date().timeIntervalSince1970 + 1 / 120)
            weakView = v
            CATransaction.flush()
        }
        XCTAssertNil(weakView)
        XCTAssertNil(weakLetters)
    }

    func testLettersFlyInAWindow() throws {
        let source = try String(contentsOfFile: #filePath.replacingOccurrences(of: "Loom2DTests/LettersTests.swift", with: "Fixtures/bubble-letters.loom"), encoding: .utf8) + "\non jump() { p2d.jump(\"m2\") }"
        let doc = try LoomCompiler.compile(source)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 380, height: 420), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.contentView = nil; window.close() }
        let v = LoomMacPageView.chrome(doc, context: .init(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 380, height: 420))
        window.contentView = v
        v.updateNow()
        XCTAssertTrue(v.handle("jump"))
        XCTAssertEqual(try v.letters().sets, 1)
        v.updateNow()
        XCTAssertEqual(try v.letters().sets, 1, "a render pass keeps them")
        let start = Date().timeIntervalSince1970
        for i in 1...20 { _ = v.display.advance(to: start + Double(i) / 120) }
        XCTAssertEqual(try v.letters().sets, 1, "still flying after 20 frames")
        RunLoop.current.run(until: Date().addingTimeInterval(0.1))
        XCTAssertEqual(try v.letters().sets, 1, "still flying after a run loop turn")
    }
}

private extension LoomMacPageView {
    func letters() throws -> (sets: Int, bodies: Int) {
        var r = try XCTUnwrap(runtime.handle?.observe([.string("letterStats")]))
        return (try XCTUnwrap(r.count()), try XCTUnwrap(r.count()))
    }
}
