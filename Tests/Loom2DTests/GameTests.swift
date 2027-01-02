import XCTest
import AppKit
@testable import Loom2D
@testable import LoomUI
import LoomCompiler
import LoomCore

final class GameTests: Loom2DTestCase {
    func view(_ source: String, size: CGSize = CGSize(width: 400, height: 600)) throws -> LoomMacPageView {
        let doc = try LoomCompiler.compile(source)
        let v = LoomMacPageView.chrome(doc, context: .init(theme: .light, localize: { $0 }), frame: NSRect(origin: .zero, size: size))
        v.updateNow()
        return v
    }

    func testKeysDragAndDrop() throws {
        let v = try view("""
        state keys = []
        state drags = 0
        state dropped = ""
        state flung = 0
        on key(code, down) { keys = keys + ["\\(code):\\(down)"] }
        on drag(id, x, y) { drags += 1 }
        on drop(id, x, y, vx, vy) { dropped = id; flung = vx }
        Physics(gravity: [0, 0]) {
            Rect().frame(width: 60, height: 60).offset(x: 170, y: 270).body(.dynamic, drag: true).id("box")
        }.frame(width: 400, height: 600)
        """)
        func key(_ type: NSEvent.EventType, _ code: UInt16, _ chars: String) -> NSEvent {
            NSEvent.keyEvent(with: type, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil, characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)!
        }
        let window = NSWindow(contentRect: v.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = v
        defer { window.close() }
        v.keyDown(with: key(.keyDown, 123, "\u{F702}"))
        v.keyUp(with: key(.keyUp, 123, "\u{F702}"))
        v.keyDown(with: key(.keyDown, 0, "a"))
        XCTAssertEqual(v.runtime.value(of: "keys"), .list([.string("left:true"), .string("left:false"), .string("a:true")]))
        let start = Date().timeIntervalSince1970
        func mouse(_ type: NSEvent.EventType, _ i: Int) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: CGPoint(x: 200 + i * 10, y: 300), modifierFlags: [], timestamp: Double(i) / 60, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        }
        v.mouseDown(with: try mouse(.leftMouseDown, 0))
        XCTAssertTrue(try v.solver().held)
        for i in 1...10 {
            v.mouseDragged(with: try mouse(.leftMouseDragged, i))
            _ = v.display.advance(to: start + Double(i) / 60)
        }
        XCTAssertGreaterThanOrEqual(v.runtime.value(of: "drags")?.asInt ?? 0, 9)
        v.mouseUp(with: try mouse(.leftMouseUp, 10))
        XCTAssertEqual(v.runtime.value(of: "dropped"), .string("box"))
        XCTAssertGreaterThan(v.runtime.value(of: "flung")?.asDouble ?? 0, 0)
    }
}

extension LoomMacPageView {
    func shapes(in root: CALayer? = nil) -> [CAShapeLayer] {
        guard let layer = root ?? self.layer else { return [] }
        var result: [CAShapeLayer] = []
        if let shape = layer as? CAShapeLayer, shape.path != nil { result.append(shape) }
        for child in layer.sublayers ?? [] { result += shapes(in: child) }
        if let mask = layer.mask { result += shapes(in: mask) }
        return result
    }
}
