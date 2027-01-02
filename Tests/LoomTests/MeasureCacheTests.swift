import XCTest
@testable import LoomCore

final class MeasureCacheTests: XCTestCase {
    func testElementStaysWithinItsMallocClass() {
        #if canImport(ObjectiveC)
        XCTAssertLessThanOrEqual(class_getInstanceSize(Element.self), 592)
        #endif
    }
}
