import Foundation
@_spi(LoomDesktop) import LoomUI
import XCTest

final class SnapshotRequestTests: XCTestCase {
    func testAViewOfATextureHasWholePixelsUpToTheLimit() {
        let sizes = [CGSize(width: 10.2, height: 5), CGSize(width: 1024, height: 256), CGSize(width: 1025, height: 1), CGSize(width: 1024, height: 256.5), .zero]
        XCTAssertEqual(sizes.map { LoomElementTexture.pixels($0, scale: 2)?.width }, [21, 2048, nil, nil, nil])
    }
}
