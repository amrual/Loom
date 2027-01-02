import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class CounterTests: LoomUITestCase {
    private func makeView(_ source: String) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 200, encoded: true)
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 200), deferred: true)
        view.updateNow()
        return view
    }

    func testDigitsAreTabularAndPlacedLikeTheWholeLine() throws {
        let view = try makeView("state n = 11\nVStack(alignment: .leading) { Text(\"\\(n)\").counter().id(\"digits\") }")
        let e = try XCTUnwrap(view.element(id: "digits"))
        let box = view.text.counterBox(e)
        XCTAssertEqual(box.key.font.digits, true)
        let line = try XCTUnwrap(box.lines.first)
        XCTAssertEqual(CTLineGetOffsetForStringIndex(line, 1, nil) * 2, CTLineGetTypographicBounds(line, nil, nil, nil), accuracy: 0.01)
        XCTAssertEqual(e.frame.width, box.size.width)
        XCTAssertEqual(view.attachmentLayers(id: "digits").flatMap { [$0] + ($0.sublayers ?? []) }.filter { $0.contents != nil }.count, 2)
        view.runtime.set("n", .int(10))
        view.updateNow()
        let after = view.text.counterBox(try XCTUnwrap(view.element(id: "digits")))
        XCTAssertEqual(after.size.width, box.size.width, accuracy: 0.01)
    }

    private func drain(timeout: TimeInterval = 5, until done: () -> Bool) {
        let deadline = Date().addingTimeInterval(timeout)
        while !done() && Date() < deadline {
            autoreleasepool {
                CATransaction.begin(); CATransaction.commit(); CATransaction.flush()
                _ = RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.005))
            }
        }
    }

    func testCounterViewIsFreedWhileAnimating() throws {
        weak var weakView: LoomMacPageView?
        weak var weakGlyph: CALayer?
        try autoreleasepool {
            let view = try makeView("state n = 9\nVStack { Text(\"\\(n)\").counter().id(\"digits\") }")
            view.runtime.set("n", .int(10))
            view.updateNow()
            weakGlyph = try XCTUnwrap(view.attachmentLayers(id: "digits").flatMap { [$0] + ($0.sublayers ?? []) }.first { $0.contents != nil })
            weakView = view
            windows.forEach { $0.contentView = nil; $0.close() }
            windows = []
        }
        drain { weakView == nil && weakGlyph == nil }
        XCTAssertNil(weakView, "LoomMacPageView with a running counter leaked")
        XCTAssertNil(weakGlyph, "counter glyph leaked")
    }

    func testCounterViewIsFreedAfterItsAnimationsEnd() throws {
        weak var weakView: LoomMacPageView?
        try autoreleasepool {
            let view = try makeView("state n = 9\nWrap { for i in range(20) { Text(\"\\(n + i)\").counter() Text(\"a\\(n)\").counter(count: \"\\(n)\") } }")
            view.window?.orderFrontRegardless()
            let labels = view.elements(where: { $0.kind == .text }, limit: 41)
            XCTAssertEqual(labels.count, 40)
            let old = labels.map { $0.style.text }
            view.runtime.set("n", .int(10))
            view.updateNow()
            XCTAssertNotEqual(view.elements(where: { $0.kind == .text }, limit: 41).map(\.style.text), old)
            RunLoop.main.run(until: Date().addingTimeInterval(0.6))
            XCTAssertEqual(view.elements(where: { $0.kind == .text }, limit: 41).count, 40)
            weakView = view
            windows.forEach { $0.contentView = nil; $0.close() }
            windows = []
        }
        drain { weakView == nil }
        XCTAssertNil(weakView, "LoomMacPageView leaked after counter animations")
    }

    func testWordsBesideACounterKeepTheirPlaceInRightToLeftText() throws {
        for (text, count) in [("5 הודעות", "5"), ("הודעות: 57", "57"), ("Alice ועוד 5 אחרים", "5")] {
            func picture(_ counter: String) throws -> Data {
                let view = try makeView("VStack(alignment: .leading) { Text(\"\(text)\").font(size: 20).monospaced(\"digits\")\(counter) }")
                CATransaction.flush()
                let scale = view.renderer.scale
                let bitmap = try XCTUnwrap(LoomBitmap(width: Int(300 * scale), height: Int(200 * scale), space: CGColorSpaceCreateDeviceRGB()))
                bitmap.context.scaleBy(x: scale, y: scale)
                view.layer?.render(in: bitmap.context)
                return try XCTUnwrap(bitmap.makeImage()?.dataProvider?.data as Data?)
            }
            let plain = try picture("")
            XCTAssertTrue(plain.contains { $0 < 128 })
            XCTAssertTrue(try picture(".counter(count: \"\(count)\")") == plain, "\(text) looks the same with a counter")
        }
    }
}
