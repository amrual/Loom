#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableHostPartsTests: HeldMotionTestCase {
    private class Control: LoomNativeControl {
        let view = LoomHostView(frame: .zero)
        var mountHost: LoomHost { view }
        var ink: LoomColor?
        func update(_ element: Element, theme: LoomTheme, animated: Bool) { ink = theme.colorOrNil(.token("ink")) }
    }

    private final class Artwork: LoomHostedArtwork {
        var ink: LoomColor?
        override func arrange(_ element: Element, size: CGSize, scale: CGFloat, theme: LoomTheme) { ink = theme.colorOrNil(.token("ink")) }
    }

    private final class Plugin: LoomViewPlugin {
        var log: [String] = []
        func didRender(_ view: LoomView) { if log.last != "render" { log.append("render") } }
        func mouseDown(_ view: LoomView, at point: CGPoint, event: LoomInputEvent) -> Bool { log.append("down \(Int(point.x))"); return true }
        func mouseUp(_ view: LoomView, at point: CGPoint) -> Bool { log.append("up"); return true }
        func detach(_ view: LoomView) { log.append("detach") }
    }

    private let window = LoomViewWindow(size: CGSize(width: 300, height: 200))

    private func view(_ source: String, size: CGSize = CGSize(width: 100, height: 40)) throws -> LoomView {
        LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
    }

    private func show(_ view: LoomView) {
        window.root.addSubview(view)
        view.updateNow()
    }

    func testMarginsShareTheChangeOfTheParent() {
        let parent = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        parent.autoresizesSubviews = true
        func child(_ mask: LoomHostView.AutoresizingMask) -> LoomHostView {
            let child = LoomHostView(frame: CGRect(x: 30, y: 20, width: 40, height: 60))
            child.autoresizingMask = mask
            parent.addSubview(child)
            return child
        }
        let centered = child([.minXMargin, .maxXMargin, .minYMargin, .maxYMargin]), trailing = child(.minXMargin), wide = child([.width, .minYMargin]), fixed = child([])
        parent.setFrameSize(CGSize(width: 160, height: 120))
        XCTAssertEqual(centered.frame, CGRect(x: 60, y: 30, width: 40, height: 60))
        XCTAssertEqual(trailing.frame, CGRect(x: 90, y: 20, width: 40, height: 60))
        XCTAssertEqual(wide.frame, CGRect(x: 30, y: 40, width: 100, height: 60))
        XCTAssertEqual(fixed.frame, CGRect(x: 30, y: 20, width: 40, height: 60))
    }

    func testTheHostedViewOfAnElementIsFoundWhileItIsMounted() throws {
        let view = try view("state shown = true\nVStack(spacing: 0) { if shown { Media(\"slot\").frame(width: 20, height: 20).id(\"slot\") } }"), control = Control()
        view.media = { _, _ in control }
        show(view)
        let element = try XCTUnwrap(view.element(id: "slot"))
        XCTAssertTrue(view.nativeView(for: element) === control.view)
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        XCTAssertNil(view.nativeView(for: element))
        XCTAssertNil(control.view.superview)
    }

    func testHostedControlsAndLayersTakeTheColorsOfTheirDocument() throws {
        let view = try view("meta tokens = [\"ink\": \"#ff0000\"]\nmeta tokensState = \"chosen\"\nstate chosen = null\nHStack { Media(\"field\").frame(width: 20, height: 20); Media(\"art\").frame(width: 20, height: 20) }")
        let control = Control(), art = Artwork(playsMedia: false)
        view.media = { element, _ in element.style.image == "field" ? control : nil }
        view.hostedLayers = { $0.style.image == "art" ? art : nil }
        show(view)
        XCTAssertEqual([control.ink, art.ink], [LoomTheme.rgb(0xff0000), LoomTheme.rgb(0xff0000)])
        view.runtime.set("chosen", ["ink": "#00ff00"])
        view.updateNow()
        XCTAssertEqual([control.ink, art.ink], [LoomTheme.rgb(0x00ff00), LoomTheme.rgb(0x00ff00)])
    }

    private final class Dial: Control, LoomNativeAnimatedControl {
        var levels: [Double] = []
        func apply(_ values: [String: Double]) { levels += values["level"].map { [$0] } ?? [] }
    }

    func testKeyframesOfAHostedViewDriveItsParametersUntilItLeaves() throws {
        let view = try view("state shown = true\nVStack { if shown { Media(\"dial\").frame(width: 20, height: 20).keyframes(duration: 1, params: [\"level\": [0, 10]]) } }"), dial = Dial()
        view.media = { _, _ in dial }
        show(view)
        XCTAssertEqual(dial.levels, [0])
        now += 0.5
        view.tickControlTimelines()
        XCTAssertEqual(try XCTUnwrap(dial.levels.last), 5, accuracy: 0.01)
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        XCTAssertTrue(view.controlTimelines.isEmpty)
        now += 0.5
        view.tickControlTimelines()
        XCTAssertEqual(try XCTUnwrap(dial.levels.last), 5, accuracy: 0.01)
    }

    func testOnlyTheSelectedSectionIsMountedAndASelectionMovesToTheNextOne() {
        let pages = (0 ..< 3).map { _ in LoomHostView(frame: .zero) }
        let sections = LoomSections(frame: CGRect(x: 0, y: 0, width: 100, height: 80), pages: pages, selected: 1)
        window.root.addSubview(sections.view)
        XCTAssertTrue(LoomSections.hosting(sections.view) === sections)
        XCTAssertEqual(pages.map { $0.superview === sections.view }, [false, true, false])
        XCTAssertEqual(pages[1].frame, CGRect(x: 0, y: 0, width: 100, height: 80))
        var selected: [Int] = []
        sections.onSelect = { selected.append($0) }
        sections.select(2, animated: false)
        XCTAssertEqual(sections.selectedIndex, 2)
        XCTAssertEqual(pages.map { $0.superview === sections.view }, [false, false, true])
        XCTAssertEqual(pages[2].frame, CGRect(x: 0, y: 0, width: 100, height: 80))
        sections.view.setFrameSize(CGSize(width: 140, height: 80))
        XCTAssertEqual(pages[2].frame.width, 140)
    }

    func testContentOfASectionIsReplaced() {
        let sections = LoomSections(frame: CGRect(x: 0, y: 0, width: 100, height: 80), count: 2), first = LoomHostView(frame: .zero), second = LoomHostView(frame: .zero)
        window.root.addSubview(sections.view)
        sections.setContent(first, at: 0)
        XCTAssertTrue(first.superview === sections.view && sections.content(at: 0) === first)
        sections.setContent(second, at: 0)
        XCTAssertNil(first.superview)
        XCTAssertEqual(second.frame, CGRect(x: 0, y: 0, width: 100, height: 80))
        sections.setContent(first, at: 5)
        XCTAssertNil(sections.content(at: 5))
    }

    func testAPluginSeesPressesBeforeTheDocument() throws {
        var made: [Plugin] = []
        LoomPlugins.register { _, document in
            guard document.meta["portablePlugin"]?.isTruthy == true else { return nil }
            made.append(Plugin())
            return made.last
        }
        let view = try view("meta portablePlugin = true\nRect().fillWidth().fillHeight().onTap { emit(\"tapped\") }")
        show(view)
        let plugin = try XCTUnwrap(view.plugin(Plugin.self))
        for kind in [LoomEventKind.primaryDown, .primaryUp] { XCTAssertTrue(view.takesPointer(HostEvent(kind, in: window, at: CGPoint(x: 7, y: 7)))) }
        XCTAssertEqual(plugin.log.filter { $0 != "render" }, ["down 7", "up"])
        XCTAssertNil(try self.view("Rect()").plugin(Plugin.self))
    }

    func testATooltipLivesAsLongAsItsOwner() throws {
        let view = try view("Rect()")
        var owner: AnyObject? = view.hostTooltips([CGRect(x: 10, y: 0, width: 20, height: 20)]) { "Tip" }
        XCTAssertEqual(view.hostTooltip(at: CGPoint(x: 15, y: 5)), "Tip")
        XCTAssertNil(view.hostTooltip(at: CGPoint(x: 5, y: 5)))
        XCTAssertNotNil(owner)
        owner = nil
        XCTAssertNil(view.hostTooltip(at: CGPoint(x: 15, y: 5)))
    }

    func testTheLayerOfAViewIsTheViewItself() {
        let view = LoomHostView(frame: CGRect(x: 10, y: 20, width: 40, height: 20))
        XCTAssertFalse(view.isAppearing)
        XCTAssertNil(view.backing)
        let layer = view.layer
        XCTAssertTrue(view.layer === layer)
        layer?.opacity = 0.5
        layer?.cornerRadius = 4
        layer?.position = CGPoint(x: 50, y: 50)
        XCTAssertEqual(view.alphaValue, 0.5)
        XCTAssertEqual(view.cornerRadius, 4)
        XCTAssertEqual(view.frame, CGRect(x: 30, y: 40, width: 40, height: 20))
        XCTAssertNil((view.backing as? LoomViewLayer)?.keyframes)
    }

    func testAChangedOverrideReachesItsScreen() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("loom-overrides-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let watcher = LoomOverrideWatcher(directory: directory), changed = expectation(description: "changed")
        changed.assertForOverFulfill = false
        let subscription = watcher.subscribe(id: "sample.screen") { changed.fulfill() }
        watcher.start { _ in }
        XCTAssertGreaterThanOrEqual(watcher.scans, 0)
        try Data("Rect()".utf8).write(to: directory.appendingPathComponent("sample.screen.loom"))
        wait(for: [changed], timeout: 10)
        withExtendedLifetime(subscription) {}
    }

    #if !canImport(Darwin)
    func testAHostThatObservesFoldersReplacesThePollUntilTheFolderIsGone() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("loom-overrides-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        var report: ((Bool) -> Void)?, stops = 0
        LoomOverrideWatcher.observeDirectory = { path, queue, changed in
            XCTAssertEqual(path, directory.path)
            report = { isGone in queue.async { changed(isGone) } }
            return { stops += 1 }
        }
        defer { LoomOverrideWatcher.observeDirectory = nil }
        let watcher = LoomOverrideWatcher(directory: directory), changed = expectation(description: "changed"), polled = expectation(description: "polled")
        let subscriptions = [watcher.subscribe(id: "sample.screen") { changed.fulfill() }, watcher.subscribe(id: "sample.other") { polled.fulfill() }]
        watcher.coalescing = 0.01
        watcher.start { _ in }
        XCTAssertEqual(watcher.scans, 1)
        try Data("Rect()".utf8).write(to: directory.appendingPathComponent("sample.screen.loom"))
        try XCTUnwrap(report)(false)
        wait(for: [changed], timeout: 10)
        XCTAssertEqual(watcher.scans, 2)
        XCTAssertEqual(stops, 0)
        try XCTUnwrap(report)(true)
        XCTAssertGreaterThanOrEqual(watcher.scans, 2)
        XCTAssertEqual(stops, 1)
        try Data("Rect()".utf8).write(to: directory.appendingPathComponent("sample.other.loom"))
        wait(for: [polled], timeout: 10)
        watcher.stop()
        XCTAssertEqual(stops, 1)
        withExtendedLifetime(subscriptions) {}
    }
    #endif

    func testAViewKeepsTheHandlersOfItsSlot() {
        final class Content {}
        var sizes = [CGSize](), windows = [Bool]()
        weak var content: Content?
        func made() -> LoomHostView {
            let slot = LoomLayerSlot(), owned = Content()
            content = owned
            slot.onResize = { withExtendedLifetime(owned) {}; sizes.append($0) }
            slot.onMove = { [weak view = slot.view] changed in
                XCTAssertEqual(view?.layer?.isInHierarchy, view?.window != nil)
                windows.append(changed)
            }
            _ = slot.view.layer
            return slot.view
        }
        autoreleasepool {
            let view = made()
            view.frame.size = CGSize(width: 20, height: 10)
            view.frame.origin.x = 5
            window.contentView?.addSubview(view)
            XCTAssertNotNil(content)
            view.removeFromSuperview()
        }
        XCTAssertEqual(sizes, [CGSize(width: 20, height: 10)])
        XCTAssertEqual(windows, [true, true])
        XCTAssertNil(content)
    }
}
#endif
