import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class LoomPipelinePolicyTests: XCTestCase {
    func testPixelSnapIsAPresenceCheck() {
        XCTAssertFalse(LoomPipelinePolicy.usesFractionalFrames(requested: false, document: Document()))
        XCTAssertTrue(LoomPipelinePolicy.usesFractionalFrames(requested: true, document: Document()))
        XCTAssertTrue(LoomPipelinePolicy.usesFractionalFrames(requested: false, document: Document(meta: ["pixelSnap": .bool(false)])))
    }

    func testPreparationRequiresTextAndChecksOnlyTextFonts() throws {
        func plan(_ views: String, started: Bool = false) throws -> Bool? {
            LoomPipelinePolicy.textPreparationPlan(alreadyStarted: started, document: try LoomCompiler.compile("VStack { \(views) }"))
        }
        XCTAssertNil(try plan("Rect().font(\"body\")"))
        XCTAssertEqual(try plan("Rect().font(\"body\") Text(\"a\")"), false)
        XCTAssertEqual(try plan("Rect().font(\"body\") Text(\"a\") Text(\"b\").font(\"body\")"), true)
        XCTAssertNil(try plan("Text(\"b\").font(\"body\")", started: true))
    }

    func testTheScaleIsSetOnlyWhenItChanges() {
        XCTAssertFalse(LoomPipelinePolicy.shouldUpdateScale(current: 2, next: 2))
        XCTAssertTrue(LoomPipelinePolicy.shouldUpdateScale(current: 2, next: 3))
    }

    func testMediaRequiresHostedLayersAndAString() {
        XCTAssertNil(LoomPipelineMediaNotification.changedDataID(hasHostedLayers: false, userInfoValue: "id"))
        XCTAssertNil(LoomPipelineMediaNotification.changedDataID(hasHostedLayers: true, userInfoValue: 1))
        XCTAssertEqual(LoomPipelineMediaNotification.changedDataID(hasHostedLayers: true, userInfoValue: "id"), "id")
    }
}
