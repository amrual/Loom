#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class ProjectionThemeTests: XCTestCase {
    private final class Surface: TestSurface, LoomViewSurface {
        var projections: [LoomTheme] = []
        init(_ request: LoomViewSurfaceRequest) { super.init(request, visibleRowsOnly: true) }
        func textMeasurer(_ theme: LoomTheme) -> TextMeasurer? {
            projections.append(theme)
            return nil
        }
    }

    override func tearDown() { LoomView.makeSurface = nil }

    func testProjectionThemeStripsLiveHooks() throws {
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
    }

    func testASearchMeasuresWithItsOwnImages() throws {
        LoomView.makeSurface = { Surface($0) }
        let document = try LoomCompiler.compile("VStack { Text(\"alpha\") }", trust: .app)
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app, startsSources: false)
        let picture = try XCTUnwrap(LoomBitmap.image([0, 0, 0, 255], width: 1, height: 1, bytesPerRow: 4, space: LoomRasterSpace.sRGB))
        _ = view.searchMeasurer(LoomTextFindProjection(image: { $0 == "own" ? picture : nil }))
        let surface = try XCTUnwrap(view.surface as? Surface)
        XCTAssertEqual(surface.projections.count, 1)
        XCTAssertTrue(surface.projections.allSatisfy { $0.images?("own") === picture && $0.images?("other") == nil })
    }
}
#endif
