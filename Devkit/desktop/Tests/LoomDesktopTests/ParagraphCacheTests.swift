import CLoomHost
import Foundation
import LoomCore
import XCTest
@testable import LoomRenderer

final class ParagraphCacheTests: XCTestCase {
    func testRepeatedHitsReturnTheRightClustersAfterAPrivateLine() {
        prepareDesktopText()
        let shaper = HostTextShaper()
        let style = shaper.style(Face(family: Palette.system, size: 14, weight: 400))
        let text = "a\u{301} 中文 🙂"
        let first = shaper.clusters(of: text, style: style)
        XCTAssertFalse(first.isEmpty)
        XCTAssertEqual(shaper.clusters(of: text, style: style), first)
        let other = shaper.withoutRemembering { shaper.clusters(of: "private", style: style) }
        XCTAssertFalse(other.isEmpty)
        XCTAssertNotEqual(first, other)
        XCTAssertEqual(shaper.clusters(of: text, style: style), first)
        XCTAssertEqual(shaper.clusters(of: text, style: style), first)
        XCTAssertFalse(loom_paragraphs_contains(shaper.paragraphs, "private", false))
    }
}
