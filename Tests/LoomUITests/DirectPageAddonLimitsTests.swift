import AppKit
import LoomApp
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class DirectPageAddonLimitsTests: LoomUITestCase {
    private final class RecordingHaptics: LoomHapticPerformer {
        var calls: [LoomHapticKind] = []
        func perform(_ kind: LoomHapticKind, timing: LoomHapticTiming) { calls.append(kind) }
    }

    func testOnlyWidgetHostCanOpenAnUntrustedDirectPage() throws {
        let doc = try LoomCompiler.compile("Text(\"widget\")", trust: .untrusted)
        let frame = CGRect(x: 0, y: 0, width: 200, height: 60)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.platform.directPage = nil
        context.pageRules = "widget"
        context.theme.images = nil
        context.theme.symbolsOnly = true
        context.maximumElements = 2048
        context.virtualizesLists = false
        context.usesFrameTimers = true
        func application(_ id: String, _ trust: LoomTrust = .untrusted) -> LoomApplicationPage {
            LoomApplicationPage(id: id, document: doc, context: context, initialState: [:], frame: frame, trust: trust)
        }
        func destination(_ id: String, _ trust: LoomTrust = .untrusted) throws -> Page {
            let target = LoomView.destination(id: id, document: doc, context: context, frame: frame, trust: trust) { (host: LoomPlatformView) in
                guard let direct = host as? LoomMacPageView else { return XCTFail("Expected direct host") }
                XCTAssertEqual(direct.session.trust, .untrusted)
                XCTAssertFalse(direct.playbackActive)
                XCTAssertTrue(direct.routesKeys)
            }
            return try Page(id, target, [:], .init(), nil)
        }
        let widget = application("widget")
        let direct = try XCTUnwrap(widget.platformView as? LoomMacPageView)
        XCTAssertEqual(direct.session.trust, .untrusted)
        XCTAssertFalse(direct.playbackActive)
        XCTAssertTrue(direct.routesKeys)
        XCTAssertEqual(direct.effectBudget, .plugin)
        direct.replaceTheme(.light)
        XCTAssertTrue(direct.theme.symbolsOnly)
        try destination("widget").close()
        for id in ["studio.preview", "miniapp", "addon", "game", "widget.preview"] {
            context.platform.directPage = id
            XCTAssertNotNil(application(id).view)
            XCTAssertThrowsError(try destination(id))
        }
        context.platform.directPage = "widget"
        XCTAssertNotNil(application("widget", .user).view)
        XCTAssertThrowsError(try destination("widget", .user))
        context.maximumElements += 1
        XCTAssertNotNil(application("widget").view)
        XCTAssertThrowsError(try destination("widget"))
        context.maximumElements -= 1
        context.pageRules = nil
        XCTAssertNotNil(application("widget").view)
        XCTAssertThrowsError(try destination("widget"))
        var refused = false
        widget.onFailure = { refused = $0.reason == .refused }
        widget.reload(context: context, document: try LoomCompiler.compile("Text(\"replacement\")"))
        XCTAssertTrue(refused)
        XCTAssertEqual(direct.session.document, doc)
    }

    func testMiniAppRequiresMatchingUserHostAndPreservesLimitsOnReload() throws {
        let document = try LoomCompiler.compile("Text(\"start\")", trust: .user)
        let frame = CGRect(x: 0, y: 0, width: 200, height: 80)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        func application(_ id: String, _ trust: LoomTrust = .user) -> LoomApplicationPage {
            LoomApplicationPage(id: id, document: document, context: context, initialState: [:], frame: frame, trust: trust)
        }
        func destination(_ id: String, _ trust: LoomTrust = .user) throws -> Page {
            let target = LoomView.destination(id: id, document: document, context: context, frame: frame, trust: trust) { (host: LoomPlatformView) in
                XCTAssertEqual((host as? LoomMacPageView)?.session.trust, .user)
            }
            return try Page(id, target, [:], .init(), nil)
        }
        context.platform.directPage = "miniapp"
        XCTAssertNotNil(application("miniapp").view)
        XCTAssertThrowsError(try destination("miniapp"))
        context.sandboxHost = .miniApp
        XCTAssertNotNil(application("miniapp", .untrusted).view)
        XCTAssertThrowsError(try destination("miniapp", .untrusted))
        for id in ["miniapp.other", "addon", "studio.preview", "game", "widget"] {
            context.platform.directPage = id
            XCTAssertNotNil(application(id).view)
            XCTAssertThrowsError(try destination(id))
        }
        context.platform.directPage = nil
        let app = application("miniapp")
        let direct = try XCTUnwrap(app.platformView as? LoomMacPageView)
        XCTAssertEqual(direct.session.trust, .user)
        XCTAssertEqual(direct.effectBudget, .plugin)
        try destination("miniapp").close()
        let replacement = try LoomCompiler.compile("Text(\"next\")", trust: .user)
        var refused = false
        app.onFailure = { refused = $0.reason == .refused }
        context.sandboxHost = nil
        app.reload(context: context, document: replacement)
        XCTAssertTrue(refused)
        XCTAssertEqual(direct.session.document, document)
        context.sandboxHost = .miniApp
        app.reload(context: context, document: replacement)
        XCTAssertEqual(direct.session.document, replacement)
        XCTAssertEqual(direct.session.trust, .user)
        context.maximumElements = 20
        let large = try LoomCompiler.compile("state count = 1\nVStack { for i in range(count) key i { Rect().frame(width: 20, height: 2) } }", trust: .user)
        let limited = LoomApplicationPage(id: "miniapp", document: large, context: context, initialState: [:], frame: frame, trust: .user)
        limited.platformView.set("count", .int(60))
        limited.platformView.updateNow()
        XCTAssertNotNil(limited.platformView.limitExceeded)
    }

    func testAppOnlyMeasuresUpdatesWhileObserved() throws {
        let view = try openPage("state count = 0\nText(count)", trust: .app)
        XCTAssertEqual(view.metrics.lastLayout, 0)
        var observed = 0.0
        view.onUpdate = { observed = $0.lastLayout }
        view.set("count", .int(1))
        view.updateNow()
        XCTAssertGreaterThan(observed, 0)
        view.onUpdate = nil
        view.set("count", .int(2))
        view.updateNow()
        XCTAssertEqual(view.metrics.lastLayout, observed)
    }

    func testUntrustedDirectPageReportsUpdateMetricsAndLimitExceeded() throws {
        let document = try LoomCompiler.compile("""
            state count = 1
            VStack(spacing: 0) {
                for i in range(count) key i {
                    Rect().frame(width: 20, height: 2)
                }
            }.frame(width: 200, height: 300)
            """, trust: .untrusted)
        let view = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 200, height: 300), trust: .untrusted, rendersInitially: false)
        var reports: [LoomMetrics] = []
        var stopped = false
        let page: any LoomPageView = view
        page.onUpdate = { metrics in
            reports.append(metrics)
            if metrics.lastFlush + metrics.lastLayout + metrics.lastRender > 0 { stopped = true }
        }
        view.updateNow()
        XCTAssertEqual(reports.count, 1)
        let first = try XCTUnwrap(reports.first)
        XCTAssertGreaterThan(first.lastFlush + first.lastLayout + first.lastRender, 0)
        XCTAssertGreaterThan(first.lastLayout, 0)
        XCTAssertEqual(page.metrics.lastLayout, first.lastLayout)
        XCTAssertTrue(stopped)

        view.set("count", .int(80))
        view.updateNow()
        XCTAssertEqual(reports.count, 2)
        let second = try XCTUnwrap(reports.last)
        XCTAssertGreaterThan(second.lastFlush + second.lastLayout + second.lastRender, 0)
        XCTAssertEqual(page.metrics.lastLayout, second.lastLayout)

        var limited = LoomUIContext(theme: .light, localize: { $0 })
        limited.maximumElements = 20
        let bounded = openPage(document: document, context: limited, frame: CGRect(x: 0, y: 0, width: 200, height: 300), trust: .untrusted)
        let boundedPage: any LoomPageView = bounded
        var sawExceeded = false
        boundedPage.onUpdate = { _ in
            if boundedPage.limitExceeded != nil { sawExceeded = true }
        }
        bounded.set("count", .int(60))
        bounded.updateNow()
        XCTAssertNotNil(boundedPage.limitExceeded)
        XCTAssertTrue(sawExceeded)
    }

    func testUntrustedDirectPageEnforcesDefaultAwaitTimeout() throws {
        var libraries = LoomLibraries([
            LoomLibrary(name: "net", summary: "", functions: [
                LoomFunction("hang", kind: .async, access: .public, summary: "")
            ])
        ])
        libraries.implementAsync("net.hang") { _, _ in }
        let document = try LoomCompiler.compile("""
            import net
            state failed = false
            on run() {
                try {
                    await net.hang()
                } catch {
                    failed = true
                }
            }
            Rect().frame(width: 100, height: 40)
            """, libraries: libraries, trust: .untrusted)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        let view = openPage(document: document, context: context, frame: CGRect(x: 0, y: 0, width: 100, height: 40), trust: .untrusted)
        var page: any LoomPageView = view
        page.defaultAwaitTimeout = 0.05
        XCTAssertEqual(page.defaultAwaitTimeout, 0.05)
        XCTAssertTrue(view.handle("run"))
        let deadline = Date().addingTimeInterval(2)
        while view.value(of: "failed") != .bool(true), Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        XCTAssertEqual(view.value(of: "failed"), .bool(true))

        let reloaded = try LoomCompiler.compile("""
            import net
            state failed = false
            on run() {
                try {
                    await net.hang()
                } catch {
                    failed = true
                }
            }
            Rect().frame(width: 120, height: 40)
            """, libraries: libraries, trust: .untrusted)
        view.update(context: context, document: reloaded)
        XCTAssertEqual(page.defaultAwaitTimeout, 0.05)
    }

    func testUntrustedDirectPageEnforcesHapticBudget() throws {
        let previousPerformer = LoomHaptics.performer
        let previousOverride = LoomHaptics.presentedOverride
        let recording = RecordingHaptics()
        LoomHaptics.performer = recording
        LoomHaptics.presentedOverride = true
        defer {
            LoomHaptics.performer = previousPerformer
            LoomHaptics.presentedOverride = previousOverride
        }
        let document = try LoomCompiler.compile("""
            import haptic
            on tapOnce() { haptic.tap("generic") }
            on spam() { for i in range(10) { haptic.tap("alignment") } }
            Rect().frame(width: 100, height: 40)
            """, trust: .untrusted)
        let view = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 100, height: 40), trust: .untrusted)
        keepWindow(view)
        view.updateNow()
        var page: any LoomPageView = view
        XCTAssertEqual(page.hapticBudget, .plugin)

        XCTAssertTrue(view.session.handle("tapOnce", [], directInput: false))
        XCTAssertTrue(recording.calls.isEmpty)

        XCTAssertTrue(view.session.handle("spam", [], directInput: true))
        XCTAssertEqual(recording.calls.count, LoomHapticBudget.plugin.callsPerAction)

        recording.calls.removeAll()
        let strict = LoomHapticBudget(actionSeconds: 2, callsPerAction: 1, tapsPerSecond: 8, patternTaps: 4, patternSeconds: 1)
        page.hapticBudget = strict
        XCTAssertEqual(page.hapticBudget, strict)
        XCTAssertTrue(view.session.handle("spam", [], directInput: true))
        XCTAssertEqual(recording.calls.count, 1)
    }
}
