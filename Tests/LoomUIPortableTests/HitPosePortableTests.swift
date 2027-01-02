import LoomCompiler
@testable import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class HitPosePortableTests: XCTestCase {
    private final class Host: LoomHitPoseHost {
        static var poses: [String: LoomTransform3D] = [:]
        static func localPose(_ e: Element) -> LoomTransform3D? { poses[e.style.id] }

        let session: LoomLayoutSession

        init(_ source: String, width: CGFloat) throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer())
            _ = session.layout(in: CGSize(width: width, height: 200))
        }

        func element(_ id: String) throws -> Element { try XCTUnwrap(session.runtime.root.style.id == id ? session.runtime.root : session.runtime.root.descendant(id: id)) }
    }

    override func tearDown() {
        Host.poses = [:]
        super.tearDown()
    }

    func testNotedPosesMarkAncestorsOnlyWhenTheElementLeavesThem() throws {
        let host = try Host("""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 20, height: 10).id("leaf")
            }.frame(width: 100, height: 100).padding(leading: 40).id("box")
        }.frame(width: 200, height: 200).id("root")
        """, width: 200)
        let leaf = try host.element("leaf"), box = try host.element("box"), root = try host.element("root")
        Host.poses["leaf"] = LoomTransform3D.identity.translatedBy(x: 10, y: 0, z: 0)
        Host.notePose(leaf, true)
        XCTAssertNotEqual(leaf.hitFlags & Host.hitPosed, 0)
        XCTAssertNotEqual(root.hitFlags & Host.hitPosedBelow, 0)
        XCTAssertNotEqual(box.hitFlags & Host.hitMovedChild, 0)
        XCTAssertEqual(box.hitFlags & Host.hitEscapes, 0)

        Host.poses["leaf"] = LoomTransform3D.identity.translatedBy(x: 100, y: 0, z: 0)
        Host.notePose(leaf, true)
        XCTAssertNotEqual(box.hitFlags & Host.hitEscapes, 0)
        XCTAssertEqual(root.hitFlags & Host.hitEscapes, 0)
        Host.notePose(leaf, false)
        XCTAssertEqual(leaf.hitFlags & Host.hitPosed, 0)
    }
}
