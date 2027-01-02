import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class WindowCountingView: NSView {
    var leftWindow = 0
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { leftWindow += 1 }
    }
}

private final class PlainProbe: LoomNativeControl {
    let view: NSView = WindowCountingView()
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

@MainActor
final class NativeHandoffTests: LoomUITestCase {
    func testANativeHandedOverToAnotherDocumentKeepsItsViewWithoutTheFactory() throws {
        let source = try openPage("""
        VStack { Media("diamond").frame(width: 40, height: 40).id("flying") }.frame(width: 300, height: 300)
        """, width: 300, height: 300, trust: .app)
        let flying = PlainProbe()
        source.media = { _, _ in flying }
        var built = 0
        let target = try openPage("""
        VStack { Spacer().frame(height: 100); Media("transfer:1").frame(width: 30, height: 30).id("slot") }.frame(width: 300, height: 300)
        """, width: 300, height: 300, trust: .app)
        target.media = { _, _ in built += 1; return PlainProbe() }
        let container = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 300))
        container.addSubview(target)
        container.addSubview(source)
        keepWindow(container)
        source.updateNow()
        target.updateNow()
        XCTAssertEqual(built, 1)
        XCTAssertTrue(flying.view.superview === source)
        XCTAssertTrue(source.releaseNative(id: "flying") === flying.view)
        target.media = { _, _ in flying }
        target.updateNow()
        XCTAssertEqual(built, 1)
        XCTAssertTrue(target.nativeView(id: "slot") === flying.view)
        XCTAssertTrue(flying.view.superview === target)
        XCTAssertEqual(flying.view.frame, try XCTUnwrap(target.pageRect(id: "slot")))
        source.updateNow()
        target.updateNow()
        XCTAssertTrue(flying.view.superview === target)
        XCTAssertNil(source.nativeView(id: "flying"))
    }

    func testAWindowOverlayHandsItsNativeToThePresenter() throws {
        let presenter = try openPage("""
        VStack { Media("transfer:1").frame(width: 30, height: 30).id("slot") }.frame(width: 300, height: 300)
        """, width: 300, height: 300, trust: .app)
        presenter.media = { _, _ in PlainProbe() }
        host(presenter)
        presenter.updateNow()
        let flying = PlainProbe()
        let overlay = try XCTUnwrap(presenter.presentWindowOverlay(try LoomCompiler.compile("""
        Media("diamond").frame(width: 40, height: 40).id("flying")
        """), media: { _, _ in flying }))
        XCTAssertTrue(flying.view.superview === overlay.view)
        XCTAssertEqual(overlay.rect(ofElement: "slot", in: presenter), overlay.view.convert(try XCTUnwrap(presenter.frame(ofElement: "slot")), from: presenter))
        XCTAssertTrue(overlay.view.releaseNative(id: "flying") === flying.view)
        presenter.media = { _, _ in flying }
        presenter.updateNow()
        XCTAssertTrue(presenter.nativeView(id: "slot") === flying.view)
        overlay.close()
        XCTAssertTrue(flying.view.superview === presenter)
    }
}
