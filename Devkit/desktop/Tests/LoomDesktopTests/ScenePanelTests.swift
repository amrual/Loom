@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

final class ScenePanelTests: ScreenTestCase {
    override var holdsClock: Bool { true }

    private func scene(_ nodes: String, camera: String = ".ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])") -> String {
        "Scene3D(camera: \(camera), background: \"#000000\") { \(nodes) }.frame(width: 200, height: 200)"
    }

    private func panel(_ views: String, _ look: String = ".material(.unlit)") -> String {
        "Panel3D(.texture, width: 2) { \(views) }.frame(width: 100, height: 100)\(look)"
    }

    private func pixel(_ screen: Screen, _ x: Int, _ y: Int) throws -> [UInt8] {
        let picture = try XCTUnwrap(screen.scenes?.picture(0)), at = (y * picture.width + x) * 4
        return Array(picture.pixels[at..<at + 4])
    }

    private var initialDraws: UInt64 = 0

    override func setUp() {
        super.setUp()
        initialDraws = loom_panel_draws()
    }

    private func drawings(_ screen: Screen) throws -> Int {
        _ = try XCTUnwrap(screen.scenes)
        return Int(loom_panel_draws() &- initialDraws)
    }

    private static let viewMatrix = (
        a: 4.512544691562653, b: 0.054422251880168915, p: 0.0026736557483673096,
        c: 0.696310636587441, d: 4.71698981244117, q: 0.0069631063379347324,
        tx: 314.0134599413723, ty: 335.88556209765375, r: 5.2627240447327495
    )

    private func unprojected(_ x: Double, _ y: Double) -> (x: Double, y: Double)? {
        let m = Self.viewMatrix
        let k = m.a * (m.d * m.r - m.q * m.ty) - m.b * (m.c * m.r - m.q * m.tx) + m.p * (m.c * m.ty - m.d * m.tx)
        guard k.isFinite, k != 0 else { return nil }
        let (ia, ib, ip) = ((m.d * m.r - m.q * m.ty) / k, (m.p * m.ty - m.b * m.r) / k, (m.b * m.q - m.p * m.d) / k)
        let (ic, id, iq) = ((m.q * m.tx - m.c * m.r) / k, (m.a * m.r - m.p * m.tx) / k, (m.p * m.c - m.a * m.q) / k)
        let (itx, ity, ir) = ((m.c * m.ty - m.d * m.tx) / k, (m.b * m.tx - m.a * m.ty) / k, (m.a * m.d - m.b * m.c) / k)
        let w = x * ip + y * iq + ir
        guard w > 0 else { return nil }
        return ((x * ia + y * ic + itx) / w, (x * ib + y * id + ity) / w)
    }

    func testFocusAndAccessibilityFramesStayStillWhenThePointerMovesOverAPerspectivePanel() throws {
        let camera = ".perspective(fov: 50, position: [2, 2, 5], target: [0, 0, 0])"
        let view = "Button(\"Focus\") { }.frame(width: 40, height: 40).id(\"focus\")"
        let screen = try open(scene(panel(view, ".rotation([0, 30, 0])"), camera: camera))
        let element = try XCTUnwrap(screen.runtime.root.children.first)
        func assertFrame(_ actual: CGRect, _ expected: CGRect, file: StaticString = #filePath, line: UInt = #line) {
            XCTAssertEqual(actual.minX, expected.minX, accuracy: 1e-6, file: file, line: line)
            XCTAssertEqual(actual.minY, expected.minY, accuracy: 1e-6, file: file, line: line)
            XCTAssertEqual(actual.width, expected.width, accuracy: 1e-6, file: file, line: line)
            XCTAssertEqual(actual.height, expected.height, accuracy: 1e-6, file: file, line: line)
        }

        let middle = CGPoint(x: element.frame.width / 2, y: element.frame.height / 2)
        screen.hover(try projected(middle), cause: .move)
        screen.key("tab", modifiers: 0)
        let control = try XCTUnwrap(screen.focused)
        XCTAssertEqual(control.style.id, "focus")
        let local = CGRect(origin: .zero, size: control.frame.size)
        let centerFrame = screen.window(control).bounds(local)
        let ring = try XCTUnwrap(screen.focusRing)
        let access = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control })
        XCTAssertFalse(access.frame.isEmpty)
        XCTAssertTrue(access.focused)
        assertFrame(ring.frame, centerFrame.insetBy(dx: -3, dy: -3))
        assertFrame(access.frame, centerFrame)

        for point in [CGPoint(x: 15, y: 25), CGPoint(x: 85, y: 75)] {
            let image = try projected(point)
            screen.hover(image, cause: .move)
            let pointerFrame = screen.window(control).bounds(local)
            XCTAssertGreaterThan(abs(pointerFrame.width - centerFrame.width) + abs(pointerFrame.height - centerFrame.height), 0.1)
            assertFrame(try XCTUnwrap(screen.focusRing).frame, ring.frame)
            let node = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control })
            assertFrame(node.frame, access.frame)
            XCTAssertTrue(node.focused)
            XCTAssertEqual(screen.window(control).bounds(local), pointerFrame)
        }
    }

    func testOffCenterNestedControlKeepsItsProjectedCenterAsThePointerMoves() throws {
        let camera = ".perspective(fov: 50, position: [2, 2, 5], target: [0, 0, 0])"
        let view = """
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                Rect().frame(width: 20, height: 20)
                Button("Focus") { }.frame(width: 20, height: 20).id("focus")
            }.frame(width: 40, height: 20).rotation(90).offset(x: 25, y: -18).id("turned")
        }.frame(width: 100, height: 100).id("container")
        """
        let screen = try open(scene(panel(view, ".rotation([0, 30, 0])"), camera: camera))
        let element = try XCTUnwrap(screen.runtime.root.children.first)
        screen.key("tab", modifiers: 0)
        let control = try XCTUnwrap(screen.focused)
        let row = try XCTUnwrap(control.parent)
        let container = try XCTUnwrap(row.parent)
        XCTAssertEqual(control.style.id, "focus")
        XCTAssertEqual(row.style.id, "turned")
        XCTAssertEqual(container.style.id, "container")
        XCTAssertTrue(container.parent === element)

        let relativeX = control.frame.midX - row.frame.width / 2
        let relativeY = control.frame.midY - row.frame.height / 2
        let expected = CGPoint(x: container.frame.minX + row.frame.midX - relativeY + 25,
                               y: container.frame.minY + row.frame.midY + relativeX - 18)
        XCTAssertGreaterThan(abs(expected.x - element.frame.width / 2) + abs(expected.y - element.frame.height / 2), 20)
        func checkCenter(_ rect: CGRect, file: StaticString = #filePath, line: UInt = #line) throws {
            XCTAssertFalse(rect.isEmpty, file: file, line: line)
            let local = try XCTUnwrap(self.unprojected(rect.midX, rect.midY), file: file, line: line)
            XCTAssertEqual(local.x, expected.x, accuracy: 1e-5, file: file, line: line)
            XCTAssertEqual(local.y, expected.y, accuracy: 1e-5, file: file, line: line)
        }

        let firstRing = try XCTUnwrap(screen.focusRing).frame
        let firstNode = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control }).frame
        try checkCenter(firstRing)
        try checkCenter(firstNode)
        for point in [CGPoint(x: 15, y: 25), CGPoint(x: 85, y: 75)] {
            screen.hover(try projected(point), cause: .move)
            let ring = try XCTUnwrap(screen.focusRing).frame
            let node = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control }).frame
            try checkCenter(ring)
            try checkCenter(node)
            XCTAssertEqual(ring, firstRing)
            XCTAssertEqual(node, firstNode)
        }
    }

    func testPaddedSliderAccessibilityKeepsItsLayerFrameWhenThePointerMoves() throws {
        let camera = ".perspective(fov: 50, position: [2, 2, 5], target: [0, 0, 0])"
        let view = "Slider(value: $value, min: 0, max: 1).padding(leading: 12, top: 8).frame(width: 60, height: 40).id(\"slider\")"
        let screen = try open("state value = 0.0\n" + scene(panel(view, ".rotation([0, 30, 0])"), camera: camera))
        let element = try XCTUnwrap(screen.runtime.root.children.first)
        let control = try XCTUnwrap(screen.element(withId: "slider"))
        XCTAssertTrue(control.parent === element)
        XCTAssertGreaterThan(control.frame.width, control.layerFrame.width)
        XCTAssertGreaterThan(control.frame.height, control.layerFrame.height)
        let middle = CGPoint(x: control.layerFrame.midX, y: control.layerFrame.midY)
        screen.hover(try projected(middle), cause: .move)
        let local = CGRect(origin: .zero, size: control.layerFrame.size)
        let initial = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control }).frame
        XCTAssertFalse(initial.isEmpty)
        let expected = screen.layer(control).bounds(local)
        XCTAssertEqual(initial.minX, expected.minX, accuracy: 1e-6)
        XCTAssertEqual(initial.minY, expected.minY, accuracy: 1e-6)
        XCTAssertEqual(initial.width, expected.width, accuracy: 1e-6)
        XCTAssertEqual(initial.height, expected.height, accuracy: 1e-6)
        let localCenter = try XCTUnwrap(self.unprojected(initial.midX, initial.midY))
        XCTAssertEqual(localCenter.x, middle.x, accuracy: 1e-5)
        XCTAssertEqual(localCenter.y, middle.y, accuracy: 1e-5)
        for point in [CGPoint(x: 15, y: 25), CGPoint(x: 85, y: 75)] {
            screen.hover(try projected(point), cause: .move)
            let native = screen.layer(control).bounds(local)
            let actual = try XCTUnwrap(screen.accessNodes(readsSensitive: true).first { $0.element === control }).frame
            XCTAssertEqual(actual, initial)
            XCTAssertGreaterThan(abs(native.width - initial.width) + abs(native.height - initial.height), 0.1)
        }
    }

    func testAMouseMoveOverAPanelAsksForAFrameOnlyWhenItChangesItsViews() throws {
        let views = "VStack(spacing: 0) { Rect().fill(\"#ff0000\").hoverColor(\"#00ff00\").frame(width: 100, height: 50); Rect().fill(\"#0000ff\").frame(width: 100, height: 50) }"
        let screen = try open(scene(panel(views)))
        func asks(_ x: Double, _ y: Double) -> Bool {
            screen.hover(CGPoint(x: x, y: y), cause: .move)
            return screen.awaitsFrame
        }
        _ = asks(100, 125)
        screen.frame(size, scale: 1, time: 1)
        XCTAssertFalse(asks(110, 125))
        XCTAssertFalse(asks(20, 20))
        XCTAssertTrue(asks(100, 75))
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(try pixel(screen, 100, 75), [0, 255, 0, 255])
        XCTAssertFalse(asks(120, 80))
        XCTAssertTrue(asks(120, 125))
        screen.frame(size, scale: 1, time: 3)
        XCTAssertEqual(try pixel(screen, 100, 75), [255, 0, 0, 255])
        XCTAssertFalse(asks(120, 130))
        XCTAssertEqual(try drawings(screen), 3)
    }

    func testAHiddenSceneGivesBackThePicturesAndDrawsThemAgain() throws {
        let screen = try open("state shown = true\nVStack { " + scene(panel("Rect().fill(\"#ff0000\")")) + ".hidden(!shown) }")
        XCTAssertGreaterThan(try XCTUnwrap(screen.scenes).bufferBytes, 200 * 200 * 4 + 100 * 100 * 4)
        screen.runtime.set("shown", .bool(false))
        screen.frame(size, scale: 1, time: 1)
        XCTAssertLessThan(try XCTUnwrap(screen.scenes).bufferBytes, 1000)
        screen.runtime.set("shown", .bool(true))
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(try drawings(screen), 2)
        XCTAssertEqual(try pixel(screen, 100, 100), [255, 0, 0, 255])
    }

    func testBodiesBesideAPanelAreDrawnAsWithoutIt() throws {
        func shot(_ node: String, body: String = ".body(.soft)", links: String = ", links: 6, width: 8") throws -> Data {
            let screen = try make("""
            VStack(spacing: 0) {
                Physics(gravity: [0, 0], paused: true) {
                    VStack { }.frame(width: 60, height: 60).background("#ff0000").offset(x: 20, y: 20)\(body)
                    Circle().fill("#00ff00").frame(width: 20, height: 20).offset(x: 150, y: 70).body(.dynamic).joint(kind: .rope, anchor: [120, 10]\(links))
                }.frame(width: 200, height: 100)
                Scene3D(camera: .ortho(size: 4)) { \(node).visible(false) }.frame(width: 200, height: 100)
            }
            """)
            let picture = try pictureData(screen)
            XCTAssertEqual(screen.document.uses(.panel3d), node != "Mesh(.box)")
            return picture
        }
        let beside = panel("Rect()", ""), drawn = try shot(beside)
        XCTAssertEqual(drawn, try shot("Mesh(.box)"))
        XCTAssertNotEqual(drawn, try shot(beside, body: ""))
        XCTAssertNotEqual(drawn, try shot(beside, links: ""))
    }

    private func projected(_ point: CGPoint) throws -> CGPoint {
        let m = Self.viewMatrix
        let w = point.x * m.p + point.y * m.q + m.r
        guard w >= 1e-6 else { XCTFail("behind eye"); return .zero }
        return CGPoint(x: (point.x * m.a + point.y * m.c + m.tx) / w, y: (point.x * m.b + point.y * m.d + m.ty) / w)
    }
}
