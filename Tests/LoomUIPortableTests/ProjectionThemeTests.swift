#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class ProjectionThemeTests: XCTestCase {
    func testProjectionThemeStripsLiveHooksAndFindInvalidationApis() throws {
        var base = LoomTheme.light
        var prefetched = false
        var wallpaperRead = false
        base.prefetchImages = { _ in prefetched = true }
        base.wallpaperProvider = { wallpaperRead = true; return (.color(LoomTheme.rgb(0x111111)), 1) }
        base.hostTextContentFilter = LoomHostTextContentFilter(id: "filter") { _, _, _, _ in }

        let document = try LoomCompiler.compile("VStack { Text(\"alpha\") }")
        let view = LoomView(document: document, context: LoomUIContext(theme: base, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app)
        view.updateNow()

        let projected = view.projectionTheme(images: { _ in nil })
        XCTAssertNil(projected.prefetchImages)
        XCTAssertNil(projected.wallpaperProvider)
        XCTAssertNil(projected.hostTextContentFilter)
        XCTAssertNotNil(projected.images)
        XCTAssertFalse(prefetched)
        XCTAssertFalse(wallpaperRead)

        let first = view.renderedTextSnapshot()
        XCTAssertTrue(view.isCurrent(first))
        view.renderedRowsDidChange()
        XCTAssertFalse(view.isCurrent(first))

        let second = view.renderedTextSnapshot()
        XCTAssertTrue(view.isCurrent(second))
        view.spoilersDidChange()
        XCTAssertFalse(view.isCurrent(second))
    }
}
#endif
