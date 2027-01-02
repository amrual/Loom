import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class GridCellMotionTests: LoomUITestCase {
    private static let faces = ["😀", "🐻", "🍔", "⚽️", "🚗", "💡", "🔣", "Ab", "жук", "👩‍👩‍👧"]
    private let size = CGSize(width: 367, height: 400)

    private func make() throws -> LoomMacPageView {
        let view = openPage(document: try LoomCompiler.compile("""
        state items = []
        ScrollView {
            LazyGrid(columns: 7, spacing: 4, cellHeight: 44) {
                for it in items key it.id {
                    ZStack { Text(it.title).font(size: 28) }.fillWidth().fillHeight().background(it.marked ? "accent@0.1" : "clear").cornerRadius(10).transition("pop").id("c\\(it.id)")
                }
            }.padding(h: 8)
        }.id("grid")
        """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(origin: .zero, size: size))
        view.renderer.scale = 2
        view.structuralAnimation = 0.25
        try show(Array(0..<400), in: view, animated: false)
        return view
    }

    private func show(_ ids: [Int], in view: LoomMacPageView, animated: Bool? = true) throws {
        let items = ids.map { id -> Value in
            let fields: [String: Value] = ["id": .int(id), "title": .string(Self.faces[id % Self.faces.count]), "marked": .bool(id % 9 == 4)]
            return .record(fields)
        }
        if let animated { view.structuralAnimation = animated ? 0.25 : 0 }
        view.runtime.set("items", .list(items))
        view.updateNow()
    }

    private func layer(_ view: LoomMacPageView, _ id: Int) throws -> LoomLayer {
        try XCTUnwrap(view.element(id: "c\(id)")?.renderObject as? LoomLayer, "\(id)")
    }

    private func isSeen(_ layer: CALayer) -> Bool { layer.frame.intersects(CGRect(origin: .zero, size: size)) }

    private func wait(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }

    private func open(_ view: LoomMacPageView) {
        let window = makeWindow(view)
        window.orderFrontRegardless()
        windows.append(window)
        CATransaction.flush()
    }

    func testACellThatIsStillShownFadesEvenIfItWasSentAway() throws {
        let view = try make()
        open(view)
        try show(Array(0..<7) + Array(200..<270) + Array(7..<200), in: view)
        let sent = try (7..<14).filter { !isSeen(try layer(view, $0)) }
        XCTAssertEqual(sent.count, 7)
        CATransaction.flush()
        let shown = try sent.map { try layer(view, $0) }
        for layer in shown { XCTAssertTrue(isSeen(try XCTUnwrap(layer.presentation()))) }
        try show(Array(0..<7) + Array(200..<270) + Array(14..<200), in: view)
        for layer in shown { XCTAssertNotNil(layer.animation(forKey: "retire")) }
    }

    func testACellThatLeftTheScreenStopsMoving() throws {
        let view = try make()
        open(view)
        func order(_ ahead: Int) -> [Int] { Array(0..<7) + Array(200..<(200 + ahead)) + Array(7..<200) }
        view.structuralAnimation = 2
        try show(order(98), in: view, animated: nil)
        CATransaction.flush()
        let sent = try layer(view, 7)
        XCTAssertNotNil(sent.animation(forKey: "position"))
        let deadline = Date(timeIntervalSinceNow: 4)
        while let shown = sent.presentation(), shown.frame.minY < 640, Date() < deadline { wait(0.02) }
        XCTAssertNotNil(sent.animation(forKey: "position"))
        try show(order(91), in: view, animated: nil)
        XCTAssertTrue(try layer(view, 7) === sent)
        XCTAssertNil(sent.animationKeys())
    }
}
