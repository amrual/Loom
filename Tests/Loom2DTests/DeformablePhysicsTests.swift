import AppKit
import LoomCompiler
import LoomCore
@testable import LoomUI
import simd
import XCTest
@testable import Loom2D

final class DeformablePhysicsTests: XCTestCase {
    private func makeView(_ source: String) throws -> LoomMacPageView {
        let doc = try LoomCompiler.compile(source)
        let view = LoomMacPageView.chrome(doc, context: .init(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 440, height: 480))
        view.updateNow()
        return view
    }

    func testDeformableLayerAndModelAreFreed() throws {
        Loom2D.install()
        weak var released: LoomMacPageView?
        weak var drawing: CALayer?
        try autoreleasepool {
            let view = try makeView("""
            import p2d
            state soft = nil
            on inspect() { soft = p2d.body("soft") }
            Physics { Circle().frame(width: 50, height: 50).body(.soft).id("soft") }.frame(width: 180, height: 120)
            """)
            _ = view.display.advance(to: Date().timeIntervalSince1970 + 1 / 60)
            released = view
            XCTAssertTrue(view.handle("inspect"))
            guard case .record? = view.runtime.value(of: "soft") else { return XCTFail("missing soft body") }
            let shape = try XCTUnwrap(view.shapes().first)
            drawing = shape
            XCTAssertNotNil(shape.path)
        }
        XCTAssertNil(released)
        CATransaction.flush()
        XCTAssertNil(drawing?.superlayer)
    }
}
