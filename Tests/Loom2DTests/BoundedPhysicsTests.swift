import XCTest
import AppKit
@testable import Loom2D
import LoomCompiler
import LoomCore
import LoomUI

final class BoundedPhysicsTests: Loom2DTestCase {
    let falling = """
    import p2d
    state shown = true
    on go() { }
    if shown {
        Physics(gravity: [0, 300], hz: 240, substeps: 8, maxBodies: 4000) {
            Rect().frame(width: 20, height: 20).offset(x: 100, y: 0).body(.dynamic).id("a")
        }.frame(width: 400, height: 6000).id("rain")
    }
    """

    func testUserPhysicsCannotMountADirectPage() throws {
        let document = try LoomCompiler.compile(falling)
        let page = LoomApplicationPage(id: "rain", document: document, context: .init(theme: .light, localize: { $0 }), initialState: [:], frame: CGRect(x: 0, y: 0, width: 400, height: 600), trust: .user)
        XCTAssertNil(page.platformView)
        XCTAssertNil(page.page)
    }
}
