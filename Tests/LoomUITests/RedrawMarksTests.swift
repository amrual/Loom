import AppKit
import XCTest
@testable import LoomUI

final class RedrawMarksTests: XCTestCase {
    private final class Drawn: NSView {
        var color = NSColor.red
        override var isFlipped: Bool { true }
        override func draw(_ dirtyRect: NSRect) {
            color.setFill()
            bounds.fill()
        }
    }

    private var windows: [NSWindow] = []

    override func tearDown() {
        LoomMacPageView.showsRedraws = false
        windows.forEach { $0.orderOut(nil) }
        super.tearDown()
    }

    private func window() -> (window: NSWindow, blocks: [CALayer]) {
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 200, height: 200), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView?.wantsLayer = true
        let blocks = (0 ..< 12).map { at -> CALayer in
            let block = CALayer()
            block.frame = CGRect(x: at % 4 * 40 + 5, y: at / 4 * 40 + 5, width: 30, height: 30)
            block.backgroundColor = CGColor(gray: 0.5, alpha: 1)
            window.contentView?.layer?.addSublayer(block)
            return block
        }
        window.orderFrontRegardless()
        windows.append(window)
        settle()
        return (window, blocks)
    }

    private func settle(_ change: () -> Void = {}) {
        LoomLayerTransaction.still(change)
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
    }

    private func marks(_ window: NSWindow) -> CAShapeLayer? { LoomRedrawMarks.windows[ObjectIdentifier(window)]?.marks }

    private func marked(_ window: NSWindow) -> CGRect? { marks(window)?.path?.boundingBoxOfPath.insetBy(dx: -1, dy: -1) }

    private func isRed(_ window: NSWindow) -> Bool { marks(window)?.strokeColor?.components?.first == 1 }

    func testOnlyWhatChangedIsMarkedInItsOwnWindow() throws {
        let (first, second) = (window(), window())
        LoomMacPageView.showsRedraws = true
        settle()
        XCTAssertNil(marked(first.window), "switching on changes nothing by itself")
        settle { first.blocks[5].backgroundColor = CGColor(gray: 0.2, alpha: 1) }
        XCTAssertEqual(marked(first.window), first.blocks[5].frame)
        XCTAssertFalse(isRed(first.window))
        XCTAssertNil(marked(second.window))
        settle { second.blocks[0].position.x += 10 }
        XCTAssertEqual(marked(second.window), CGRect(x: 5, y: 5, width: 40, height: 30), "where it was and where it is")
        settle { second.blocks[3].removeFromSuperlayer() }
        XCTAssertEqual(marked(second.window), second.blocks[3].frame, "what left")
    }

    func testAPageAtRestAndCoreAnimationGetNoNewMarks() throws {
        let page = window()
        LoomMacPageView.showsRedraws = true
        settle { page.blocks[1].opacity = 0.5 }
        let path = try XCTUnwrap(marks(page.window)?.path)
        let turning = CABasicAnimation(keyPath: "transform.rotation")
        (turning.toValue, turning.duration, turning.repeatCount) = (6, 0.1, .infinity)
        settle { page.blocks[2].add(turning, forKey: "turn") }
        for _ in 0 ..< 5 { settle() }
        XCTAssertTrue(marks(page.window)?.path === path)
        RunLoop.main.run(until: Date().addingTimeInterval(LoomRedrawMarks.fade))
        XCTAssertEqual(marks(page.window)?.presentation()?.opacity ?? 0, 0, accuracy: 0.01)
        XCTAssertTrue(marks(page.window)?.path === path)
    }

    func testAViewDrawnAgainIsMarkedAndANewTreeIsRed() throws {
        let page = window(), view = Drawn(frame: CGRect(x: 10, y: 140, width: 50, height: 20))
        page.window.contentView?.addSubview(view)
        settle()
        LoomMacPageView.showsRedraws = true
        settle { view.needsDisplay = true }
        let frame = try XCTUnwrap(view.layer).convert(view.bounds, to: marks(page.window))
        XCTAssertEqual(marked(page.window), frame)
        settle {
            page.blocks.forEach { $0.removeFromSuperlayer() }
            view.removeFromSuperview()
            for block in page.blocks.map(\.frame) {
                let fresh = CALayer()
                (fresh.frame, fresh.backgroundColor) = (block, CGColor(gray: 0.1, alpha: 1))
                page.window.contentView?.layer?.addSublayer(fresh)
            }
        }
        XCTAssertTrue(isRed(page.window))
        XCTAssertEqual(marked(page.window)?.size, page.window.frame.size)
    }

    func testSwitchingOffRemovesEveryLayerAtOnceAndNothingListens() throws {
        let page = window()
        let layers = { (page.window.contentView?.superview?.layer?.sublayers ?? []) }
        let before = layers()
        settle { page.blocks[0].opacity = 0.5 }
        XCTAssertEqual(layers(), before, "nothing is added while it is off")
        LoomMacPageView.showsRedraws = true
        settle { page.blocks[0].opacity = 0.6 }
        XCTAssertEqual(layers().count, before.count + 1)
        XCTAssertEqual(page.window.accessibilityChildren()?.count ?? 0, 0)
        LoomMacPageView.showsRedraws = false
        XCTAssertEqual(layers(), before)
        settle { page.blocks[0].opacity = 0.7 }
        XCTAssertEqual(layers(), before)
        XCTAssertTrue(LoomRedrawMarks.windows.isEmpty)
    }
}
