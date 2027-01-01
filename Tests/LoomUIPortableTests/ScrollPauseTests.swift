import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class ScrollPauseTests: XCTestCase {
    func testTheScrollAreasOfAPageAreFoundWithoutItsOtherRows() throws {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        component Strip(n) { VStack { Text(n) if n % 2 == 0 { ScrollView(.horizontal) { Text(n) } } else { Text("none") } } }
        ScrollView { VStack { for i in range(6) key i { Strip(i) } for i in range(50) key i { HStack { Text(i) } } ScrollView { Text("last") } } }
        """), trust: .app)), found = runtime.scrollElements()
        var all: [Int32: [ObjectIdentifier]] = [:]
        runtime.root.forEachInSubtree { if $0.kind.isScroll { all[$0.node, default: []].append(ObjectIdentifier($0)) } }
        XCTAssertGreaterThan(all.values.joined().count, 4)
        XCTAssertEqual(found.mapValues { $0.map(ObjectIdentifier.init) }, all)
    }
}
