import Foundation
import LoomCompiler
@testable import LoomCore
import XCTest

final class LazyAnchorTests: XCTestCase {
    private func makeLazyRuntime(items: [Value]) throws -> (LoomRustSession, Element) {
        let source = """
        state items = []
        ScrollView {
            LazyVStack {
                for item in items key item.id {
                    HStack {
                        Text(item.title)
                    }
                }
            }
        }
        """
        let runtime = try loomRuntime(source, trust: .app)
        runtime.set("items", .list(items))
        _ = runtime.flush()
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        for index in 0 ..< list.rowCount {
            runtime.realize(list, row: index)
        }
        _ = runtime.flush()
        return (runtime, list)
    }

    func testRealizedRowTextIsAttached() throws {
        let items: [Value] = [
            .record(["id": .string("a"), "title": .string("Alpha")]),
            .record(["id": .string("b"), "title": .string("Beta")]),
        ]
        let (runtime, list) = try makeLazyRuntime(items: items)
        let secondRow = list.children[1]
        let textElement = secondRow.children[0]
        XCTAssertTrue(LoomLazyAnchor.isAttached(textElement, in: runtime))
    }

    func testPlainTextIsAttached() throws {
        let source = """
        VStack {
            Text("Plain")
        }
        """
        let runtime = try loomRuntime(source, trust: .app)
        let text = runtime.root.children[0]
        XCTAssertTrue(LoomLazyAnchor.isAttached(text, in: runtime))
    }
}
