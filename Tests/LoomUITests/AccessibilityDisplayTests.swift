import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class AccessibilityDisplayTests: XCTestCase {
    private let source = """
    VStack {
        Text(env.reduceMotion ? "still" : "moving").id("motion")
        Text(env.reduceTransparency ? "opaque" : "clear").id("transparency")
    }
    """

    func testALayerHostReadsAndFollowsTheSystemSettings() throws {
        hold(LoomAccessibilityDisplay.reduceMotion, { true }) { LoomAccessibilityDisplay.reduceMotion = $0 }
        hold(LoomAccessibilityDisplay.reduceTransparency, { false }) { LoomAccessibilityDisplay.reduceTransparency = $0 }
        let host = LoomLayerHost(document: try LoomCompiler.compile(source), size: CGSize(width: 100, height: 60))
        XCTAssertEqual(host.element(id: "motion")?.style.text, "still")
        XCTAssertEqual(host.element(id: "transparency")?.style.text, "clear")
        LoomAccessibilityDisplay.reduceMotion = { false }
        LoomAccessibilityDisplay.reduceTransparency = { true }
        LoomAccessibilityDisplay.refresh()
        host.updateNow()
        XCTAssertEqual(host.element(id: "motion")?.style.text, "moving")
        XCTAssertEqual(host.element(id: "transparency")?.style.text, "opaque")
    }

    func testAViewReadsTheSystemSettingsAndAChangeRunsOnChange() throws {
        hold(LoomAccessibilityDisplay.reduceMotion, { true }) { LoomAccessibilityDisplay.reduceMotion = $0 }
        let doc = """
        state changes = 0
        VStack {
            Text(env.reduceMotion ? "still" : "moving").id("motion")
        }.onChange(of: env.reduceMotion) { changes = changes + 1 }
        """
        let view = try openPage(doc, width: 100, height: 60)
        XCTAssertEqual(view.element(id: "motion")?.style.text, "still")
        LoomAccessibilityDisplay.reduceMotion = { false }
        LoomAccessibilityDisplay.refresh()
        view.updateNow()
        XCTAssertEqual(view.element(id: "motion")?.style.text, "moving")
        XCTAssertEqual(view.runtime.value(of: "changes"), .int(1))
    }

    @available(macOS 14.0, *)
    func testADirectPageReadsAndFollowsTheSystemSettings() throws {
        hold(LoomAccessibilityDisplay.reduceMotion, { true }) { LoomAccessibilityDisplay.reduceMotion = $0 }
        hold(LoomAccessibilityDisplay.reduceTransparency, { true }) { LoomAccessibilityDisplay.reduceTransparency = $0 }
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.platform.directPage = "settings"
        let app = LoomApplicationPage(id: "settings", document: try LoomCompiler.compile(source), context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 100, height: 60), trust: .app)
        let page = try XCTUnwrap(app.platformView as? LoomMacPageView)
        app.startSources()
        page.updateNow()
        XCTAssertTrue(page.reducedMotion)
        XCTAssertEqual(app.value(of: "env.reduceTransparency"), .bool(true))
        LoomAccessibilityDisplay.reduceMotion = { false }
        LoomAccessibilityDisplay.reduceTransparency = { false }
        LoomAccessibilityDisplay.refresh()
        XCTAssertFalse(page.reducedMotion)
        page.updateNow()
        XCTAssertEqual(app.value(of: "env.reduceMotion"), .bool(false))
        XCTAssertEqual(app.value(of: "env.reduceTransparency"), .bool(false))
        app.page?.close()
    }

    @available(macOS 14.0, *)
    func testAnOpenPageOfEitherKindTurnsWithTheInterface() throws {
        let document = try LoomCompiler.compile("HStack(spacing: 0) { Rect().frame(width: 20, height: 20).id(\"first\"); Spacer(); Text(env.rtl ? \"right\" : \"left\") }.frame(width: 100, height: 60)")
        var places: [[CGFloat?]] = []
        for id in ["default", "turned"] {
            var context = LoomUIContext(theme: .light, localize: { $0 })
            context.platform.directPage = id == "default" ? nil : id
            let app = LoomApplicationPage(id: "turned", document: document, context: context, initialState: [:], frame: CGRect(x: 0, y: 0, width: 100, height: 60), trust: .app)
            defer { LoomMacPageView.setInterfaceRightToLeft(false); app.page?.close() }
            app.startSources()
            XCTAssertTrue(app.platformView is LoomMacPageView)
            places.append([false, true, false].map { on in
                LoomMacPageView.setInterfaceRightToLeft(on)
                app.platformView.updateNow()
                XCTAssertEqual(app.value(of: "env.rtl")?.isTruthy == true, on, id)
                return app.platformView.pageRect(id: "first")?.minX
            })
        }
        XCTAssertEqual(places[0], [0, 80, 0])
        XCTAssertEqual(places[1], places[0])
    }
}
