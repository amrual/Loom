import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class HostedClipPlanTests: XCTestCase {
    func testClippingViewsAndHorizontalViewportsClip() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        VStack {
            ZStack {}.id("clip").clip()
            ZStack {}.id("plain")
            ScrollView(.horizontal) { Rect() }.id("strip")
            Pager(selection: 0) { Rect() }.id("pager")
        }
        """), trust: .app)
        var found: [String: Element] = [:]
        runtime.root.forEachDescendant { if !$0.style.id.isEmpty { found[$0.style.id] = $0 } }
        func clip(_ id: String, _ viewports: Bool) throws -> HostedClipPlan.Clip? { HostedClipPlan.clip(of: try XCTUnwrap(found[id], id), viewports: viewports) }
        XCTAssertEqual(try clip("clip", false), .bounds)
        XCTAssertEqual(try clip("clip", true), .bounds)
        XCTAssertNil(try clip("plain", true))
        XCTAssertNotEqual(try clip("strip", false), .viewport)
        XCTAssertEqual(try clip("strip", true), .viewport)
        XCTAssertNotEqual(try clip("pager", true), .viewport)
    }
}
