import AppKit
@testable import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class HostedEditorPageTests: XCTestCase {
    private final class Slot: LoomNativeControl {
        let view: NSView
        init(_ view: NSView) { self.view = view }
        func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
    }

    private func editor(_ text: String, _ size: CGSize) -> (editor: LoomTextKitEditor, view: LoomMacPageView) {
        let view = editorPage(NSRect(origin: .zero, size: size))
        let editor = LoomTextKitEditor(attributes: [.font: NSFont.systemFont(ofSize: 15), .foregroundColor: NSColor.black])
        editor.caretBlinkInterval = 0
        editor.attach(to: view)
        editor.setAttributedText(NSAttributedString(string: text, attributes: editor.defaultAttributes))
        return (editor, view)
    }

    private func show(_ source: String, _ size: CGSize, _ view: NSView) throws -> (app: LoomApplicationPage, host: LoomMacPageView, window: NSWindow) {
        let app = LoomApplicationPage(id: nil, document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: [:],
                                      frame: NSRect(origin: .zero, size: size), media: { _, _ in Slot(view) }, trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = makeWindow(host, frame: host.frame, deferred: true)
        app.startSources()
        host.updateNow()
        window.displayIfNeeded()
        return (app, host, window)
    }

    private func ink(_ layer: CALayer, _ area: CGRect) throws -> Int {
        let bytes = [UInt8](try picture(of: layer, area, scale: 1))
        return stride(from: 3, to: bytes.count, by: 4).reduce(0) { bytes[$1] > 40 ? $0 + 1 : $0 }
    }

    func testRaisedViewsStandOverAHostedEditorAndLetClicksThrough() throws {
        let (editor, view) = editor("emoji under a picture", CGSize(width: 200, height: 40))
        let (app, host, window) = try show("""
        ZStack(alignment: .topLeading) {
            Media("editor").frame(width: 200, height: 40)
            Rect().fill("#ff0000").frame(width: 20, height: 20).aboveNatives().hitThrough()
        }
        """, view.frame.size, view)
        defer { app.page?.close(); window.close() }
        XCTAssertTrue(host.hitTest(CGPoint(x: 10, y: 10)) === view)
        XCTAssertTrue(host.hitTest(CGPoint(x: 100, y: 10)) === view)
        host.layoutSubtreeIfNeeded()
        let image = try coreAnimationImage(of: try XCTUnwrap(host.layer))
        let color = try XCTUnwrap(image.colorAt(x: 10, y: image.pixelsHigh - 10)), other = try XCTUnwrap(image.colorAt(x: 10, y: 10))
        XCTAssertTrue([color, other].contains { $0.redComponent > 0.9 && $0.greenComponent < 0.2 })
        XCTAssertTrue(window.makeFirstResponder(view))
        editor.select(NSRange(location: 0, length: 5))
        view.insertText("x", replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(editor.string, "x under a picture")
    }

    func testAWheelOverAShortEditorReachesWhatLiesBehindItBeforeAndAfterTheFirstLayout() throws {
        final class Behind: NSView {
            var wheels = 0
            override func scrollWheel(with event: NSEvent) { wheels += 1 }
        }
        let size = CGSize(width: 200, height: 40), (_, view) = editor("short", size)
        let behind = Behind(frame: NSRect(origin: .zero, size: size))
        let window = makeWindow(behind, frame: behind.frame, deferred: true)
        defer { window.close() }
        behind.addSubview(view)
        view.scrollWheel(with: wheel(dy: -10, phase: 1))
        XCTAssertEqual(behind.wheels, 1)
        behind.layoutSubtreeIfNeeded()
        view.scrollWheel(with: wheel(dy: -10, phase: 2))
        XCTAssertEqual(behind.wheels, 2)
        view.frame.size = .zero
        view.scrollWheel(with: wheel(dy: -10, phase: 2))
        XCTAssertEqual(behind.wheels, 3)

        let (_, hidden) = editor("no size yet", .zero)
        behind.addSubview(hidden)
        hidden.scrollWheel(with: wheel(dy: -10, phase: 1))
        XCTAssertEqual(behind.wheels, 4)
    }

    func testAVeryLongTextIsDrawnToItsEnd() throws {
        let (editor, view) = editor(Array(repeating: "a line of the long text", count: 1500).joined(separator: "\n"), CGSize(width: 200, height: 40))
        let height = editor.contentSize.height
        XCTAssertGreaterThan(height, 20_000)
        let (app, host, window) = try show("ScrollView { Media(\"editor\").frame(width: 200, height: \(Int(height))) }.fillWidth().fillHeight().id(\"scroll\")", CGSize(width: 200, height: 300), view)
        defer { app.page?.close(); window.close() }
        XCTAssertEqual(view.frame.height, CGFloat(Int(height)))
        for offset in [0, 9_000, Int(height) - 300] {
            host.scrollPage(to: CGFloat(offset), animated: false)
            host.updateNow()
            window.displayIfNeeded()
            let layer = try XCTUnwrap(view.layer)
            XCTAssertFalse(layer is LoomRootLayer)
            XCTAssertEqual(view.visibleRect.minY, CGFloat(offset), accuracy: 1)
            XCTAssertGreaterThan(try ink(layer, CGRect(x: 0, y: CGFloat(offset), width: 200, height: 300)), 500)
        }
    }

    func testAnEditorInAScrollIsDrawnWhileFingersMoveIt() throws {
        hold(LoomFrameClock.assumeVisible, true) { LoomFrameClock.assumeVisible = $0 }
        LoomHeadless.start()
        let (editor, view) = editor(Array(repeating: "a line of the long text", count: 400).joined(separator: "\n"), CGSize(width: 200, height: 40))
        let height = editor.contentSize.height
        let (app, host, window) = try show("ScrollView { Media(\"editor\").frame(width: 200, height: \(Int(height))) }.fillWidth().fillHeight().id(\"scroll\")", CGSize(width: 200, height: 300), view)
        defer { app.page?.close(); window.close() }
        for (distance, phase) in [(Int32(0), Int64(1)), (-60, 2), (-60, 2), (-60, 2), (0, 4)] {
            host.scrollWheel(with: wheel(dy: distance, phase: phase))
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 1.0 / 60))
            let offset = try XCTUnwrap(host.scrollView("scroll")).scrollOffset.y
            XCTAssertEqual(view.visibleRect, CGRect(x: 0, y: offset, width: 200, height: 300))
            XCTAssertGreaterThan(try ink(try XCTUnwrap(view.layer), view.visibleRect), 500)
        }
        XCTAssertGreaterThan(view.visibleRect.minY, 100)
    }

    func testABlankApplicationPageHostsAnEditor() throws {
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let app = LoomApplicationPage(id: nil, document: Document(nodes: [Node(kind: .spacer)]), context: context, initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 40), trust: .app)
        let view = try XCTUnwrap(app.platformView), window = makeWindow(view, frame: view.frame, deferred: true)
        defer { window.close() }
        let editor = LoomTextKitEditor(attributes: [.font: NSFont.systemFont(ofSize: 15), .foregroundColor: NSColor.black])
        editor.attach(to: view)
        editor.setAttributedText(NSAttributedString(string: "typed", attributes: editor.defaultAttributes))
        window.displayIfNeeded()
        XCTAssertGreaterThan(try ink(try XCTUnwrap(view.layer), view.bounds), 50)
    }
}
