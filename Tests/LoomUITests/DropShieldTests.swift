import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

private final class DroppableField: LoomNativeControl {
    let view: NSView = {
        let field = NSTextView(frame: .zero)
        field.registerForDraggedTypes([.fileURL, .string])
        return field
    }()
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

final class ShieldDraggingInfo: NSObject, NSDraggingInfo {
    let draggingPasteboard: NSPasteboard
    var draggingLocation: NSPoint
    weak var window: NSWindow?

    init(files: [String], location: NSPoint, window: NSWindow?) {
        draggingPasteboard = NSPasteboard(name: NSPasteboard.Name("loom.test.shield.\(UUID().uuidString)"))
        draggingPasteboard.clearContents()
        draggingPasteboard.writeObjects(files.map { URL(fileURLWithPath: $0) as NSURL })
        draggingLocation = location
        self.window = window
    }

    deinit { draggingPasteboard.releaseGlobally() }

    var draggingDestinationWindow: NSWindow? { window }
    var draggingSourceOperationMask: NSDragOperation = .copy
    var draggedImageLocation: NSPoint { draggingLocation }
    var draggedImage: NSImage? { nil }
    var draggingSource: Any?
    var draggingSequenceNumber: Int { 1 }
    func slideDraggedImage(to screenPoint: NSPoint) {}
    var draggingFormation: NSDraggingFormation = .default
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 1
    func enumerateDraggingItems(options enumOpts: NSDraggingItemEnumerationOptions = [], for view: NSView?, classes classArray: [AnyClass], searchOptions: [NSPasteboard.ReadingOptionKey: Any] = [:], using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void) {}
    var springLoadingHighlight: NSSpringLoadingHighlight { .none }
    func resetSpringLoading() {}
}

final class DropShieldTests: LoomUITestCase {
    private func makeView(_ source: String) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 200, trust: .app)
        view.backgroundToken = "clear"
        view.media = { _, _ in DroppableField() }
        keepWindow(view, deferred: true)
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private func scene(raised: Bool) throws -> String {
        let source = try Self.fixture("drop-shield")
        return raised ? source : source.replacingOccurrences(of: ".aboveNatives()", with: "")
    }

    private func drag(_ view: LoomMacPageView, _ point: CGPoint) -> ShieldDraggingInfo {
        ShieldDraggingInfo(files: ["/tmp/a.jpg", "/tmp/b.mov"], location: view.convert(point, to: nil), window: view.window)
    }

    func testARaisedDropTargetPutsAShieldOverTheNativeViewsInItsFrame() throws {
        let view = try makeView(scene(raised: true))
        XCTAssertEqual(view.pageRect(id: "zone"), CGRect(x: 10, y: 0, width: 260, height: 190))
        XCTAssertTrue(view.registeredDraggedTypes.contains(.fileURL))
        let point = CGPoint(x: 50, y: 150)
        let field = try XCTUnwrap(view.nativeView(id: "field") as? NSTextView)
        XCTAssertTrue(field.registeredDraggedTypes.contains(.string))
        XCTAssertTrue(view.hitTest(view.convert(point, to: view.superview)) === field)
    }

    func testADropTargetThatIsNotRaisedLeavesNativeViewsTheirDrags() throws {
        let view = try makeView(scene(raised: false))
        let field = try XCTUnwrap(view.nativeView(id: "field"))
        XCTAssertTrue(field.registeredDraggedTypes.contains(.fileURL))
        XCTAssertTrue(view.hitTest(view.convert(CGPoint(x: 50, y: 150), to: view.superview)) === field)
    }

    func testTheShieldHandsDragsOverANativeViewToTheDocument() throws {
        let view = try makeView(scene(raised: true))
        let overField = CGPoint(x: 60, y: 150)
        XCTAssertEqual(view.draggingEntered(drag(view, overField)), .copy)
        XCTAssertEqual(view.runtime.value(of: "count"), .int(2))
        let card = view.rect(of: try XCTUnwrap(view.element(id: "card")))
        let drop = drag(view, CGPoint(x: card.midX, y: card.midY))
        XCTAssertEqual(view.draggingUpdated(drop), .copy)
        XCTAssertTrue(view.prepareForDragOperation(drop))
        XCTAssertTrue(view.performDragOperation(drop))
        XCTAssertEqual(view.runtime.value(of: "dropped"), .list([.string("/tmp/a.jpg"), .string("/tmp/b.mov")]))
        XCTAssertEqual(view.runtime.value(of: "count"), .int(-1))
    }

    func testFilesComeFromTheirAddressesOrFromTheOldListOfNames() {
        let board = NSPasteboard(name: NSPasteboard.Name("loom.test.names.\(UUID().uuidString)"))
        defer { board.releaseGlobally() }
        board.clearContents()
        board.writeObjects([URL(fileURLWithPath: "/tmp/a.png") as NSURL])
        XCTAssertEqual(LoomDropContents(board).files, ["/tmp/a.png"])
        board.declareTypes([LoomDropContents.filenames], owner: nil)
        board.setPropertyList(["/tmp/old.png"], forType: LoomDropContents.filenames)
        XCTAssertEqual(LoomDropContents(board).files, ["/tmp/old.png"])
    }

    func testTheShieldGoesAwayWithItsDropTarget() throws {
        let view = try makeView(scene(raised: true))
        XCTAssertNotNil(view.pageRect(id: "zone"))
        view.runtime.set("shielded", .bool(false))
        view.updateNow()
        XCTAssertNil(view.pageRect(id: "zone"))
        XCTAssertEqual(view.draggingEntered(drag(view, CGPoint(x: 50, y: 150))), [])
        XCTAssertEqual(view.runtime.value(of: "count"), .int(-1))
    }
}
