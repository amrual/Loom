import LoomBridge
import LoomCore
@testable import LoomUI
@testable import Loom2D
@testable import LoomTools
import XCTest

class Loom2DTestCase: XCTestCase {
    override func setUp() {
        super.setUp()
        Loom2D.install()
    }
}

enum GalleryFixtures {
    static let pages = LoomDemoCatalog.read(
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../Fixtures")
    ).engine

    static func page(_ id: String) -> LoomGalleryPage? {
        pages.first { $0.id == id }
    }
}

extension LoomMacPageView {
    func solver() throws -> (bodies: Int, steps: Int, held: Bool, running: Bool) {
        var r = try XCTUnwrap(runtime.handle?.observe([.string("physicsStats")]))
        _ = try XCTUnwrap(r.count())
        let count = try XCTUnwrap(r.count())
        let steps = try XCTUnwrap(r.integer(8))
        _ = try XCTUnwrap(r.integer(8))
        return (count, Int(steps), try XCTUnwrap(r.byte()) == 1, try XCTUnwrap(r.byte()) == 1)
    }

    func drawn(_ name: String) throws -> CGRect {
        let item = try XCTUnwrap(attachmentLayers(id: name).first)
        XCTAssertNotNil(item.superlayer)
        return item.convert(item.bounds, to: layer)
    }

    func unposed(_ name: String) throws -> CGRect {
        var reader = try XCTUnwrap(runtime.handle?.observe([.string("bodyLayout"), .string(name)]))
        return try XCTUnwrap(reader.rect())
    }
}
