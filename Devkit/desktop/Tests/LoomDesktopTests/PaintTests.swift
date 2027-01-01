@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class PaintTests: ScreenTestCase {
    private func label(_ source: String) throws -> (LoomTestPage, Element, Typesetter) {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(source))
        var found: Element?
        runtime.root.forEachDescendant { if $0.style.id == "label" { found = $0 } }
        let type = try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil))
        return (runtime, try XCTUnwrap(found), type)
    }

    func testARevealedSpoilerIsNotKept() throws {
        let (_, label, type) = try label("VStack { Text(spans: [[\"text\": \"open \"], [\"text\": \"secret\", \"spoiler\": true]]).id(\"label\") }")
        func shown() -> [Double] { type.content(label, drawing: true).marks.map(\.shown) }
        XCTAssertEqual(shown(), [0])
        type.spoilers.reveal(label)
        type.spoilers.time += 60
        XCTAssertEqual(shown(), [1])
    }

    func testTextFollowsItsContainerAndTheTheme() throws {
        let (runtime, label, type) = try label("""
        state loud = false
        VStack { HStack { Text("Hi").id("label") } }.font(size: loud ? 30 : 12).color(loud ? .red : .accent)
        """)
        func text() -> ElementText { type.text(label, drawing: true) }
        let first = text(), red = type.palette.colors["red"]
        XCTAssertTrue(first === text())
        XCTAssertEqual(first.content.spans.map(\.face.size), [12])
        XCTAssertEqual(first.content.tint, type.palette.colors["accent"])
        runtime.set("loud", .bool(true))
        runtime.flush()
        XCTAssertEqual(text().content.spans.map(\.face.size), [30])
        XCTAssertEqual(text().content.tint, red)
        type.palette = try Palette(file: nil, name: "Night")
        XCTAssertNotEqual(type.palette.colors["red"], red)
        XCTAssertEqual(text().content.tint, type.palette.colors["red"])
    }
}
