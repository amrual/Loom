import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class CountedView: NSTextView {
    var moves = 0
    override func viewWillMove(toSuperview newSuperview: NSView?) {
        moves += 1
        super.viewWillMove(toSuperview: newSuperview)
    }
}

private final class NamedControl: LoomNativeControl {
    let name: String
    let view: NSView
    let followsAncestorMotion: Bool, followsAncestorOpacity: Bool
    init(_ name: String, follows: Bool = false) {
        self.name = name
        (followsAncestorMotion, followsAncestorOpacity) = (follows, follows)
        view = CountedView(frame: .zero)
    }
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
}

final class PresentedNativeOrderTests: XCTestCase {
    private final class Stage {
        let view: LoomMacPageView
        let host: LoomPresentationHost
        let window: NSWindow
        var made: [String: NamedControl] = [:]
        var created = 0

        init(_ document: Document) throws {
            view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 300, height: 200), trust: .app, rendersInitially: false)
            host = LoomPresentationHost(frame: view.bounds)
            window = makeWindow(view, deferred: true)
            view.media = { [unowned self] e, _ in
                created += 1
                let control = NamedControl(e.style.image)
                made[e.style.image] = control
                return control
            }
            view.addSubview(host)
            view.updateNow()
            view.present(try XCTUnwrap(view.element(id: "container")).style.id, in: host)
            view.updateNow()
        }

        var order: [String] { host.subviews.compactMap { v in made.values.first { $0.view === v }?.name } }

        func set(_ name: String, _ value: Value) {
            view.runtime.set(name, value)
            view.updateNow()
        }

        func moves(_ name: String) -> Int { (made[name]?.view as? CountedView)?.moves ?? -1 }
    }

    private let source = """
    state names = ["content", "header", "blur", "footer"]
    state late = true
    ZStack(alignment: .topLeading) {
        ZStack(alignment: .topLeading) {
            for n in names key n { Media(n).frame(width: 200, height: 120) }
            if late { Media("last").frame(width: 100, height: 20).id("last") }
        }.frame(width: 200, height: 120).id("container")
    }
    """

    func testEveryOpeningStacksNativesInDocumentOrder() throws {
        let document = try LoomCompiler.compile(source)
        for opening in 0 ..< 50 {
            let stage = try Stage(document)
            XCTAssertEqual(stage.order, ["content", "header", "blur", "footer", "last"], "opening \(opening)")
            stage.window.close()
        }
    }

    func testDirectPagePlaysParentTracksAndExcludesProtectedMedia() throws {
        let doc = try LoomCompiler.compile("""
            state on = false
            ZStack(alignment: .topLeading) {
                ZStack {
                    Media("probe").frame(width: 40, height: 24).opacity(0.5)
                }.frame(width: 40, height: 24).keyframes(
                    rotation: on ? [0, 90] : [], x: on ? [0, 20] : [],
                    opacity: on ? [0.2, 1] : [], duration: 0.4, curve: "linear")
                ZStack { Media("protected").frame(width: 20, height: 20) }.preventsCapture()
            }.opacity(0.5).fillWidth().fillHeight()
            """)
        for (choice, follows) in [("off", true), ("off", false), ("slots", true), ("slots", false)] {
            var context = LoomUIContext(theme: .light, localize: { $0 })
            context.platform.directPage = choice
            var mounted: [String: NamedControl] = [:]
            let app = LoomApplicationPage(id: "slots", document: doc, context: context, initialState: [:],
                                          frame: CGRect(x: 0, y: 0, width: 300, height: 200), media: { element, _ in
                let control = NamedControl(element.style.image, follows: follows)
                mounted[element.style.image] = control
                return control
            }, trust: .app)
            let host = try XCTUnwrap(app.platformView)
            XCTAssertEqual(host is LoomMacPageView, choice == "slots")
            let window = NSWindow(contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = host
            defer { window.close() }
            app.startSources()
            app.set(["on": .bool(true)])
            host.updateNow()
            if choice == "slots" { XCTAssertEqual(Array(mounted.keys), ["probe"]) }
            let layer = try XCTUnwrap(mounted["probe"]?.view.layer)
            let paths = layer.animationKeys()?.compactMap { (layer.animation(forKey: $0) as? CAKeyframeAnimation)?.keyPath } ?? []
            XCTAssertEqual(paths.contains("transform"), follows, choice)
            XCTAssertEqual(paths.contains("opacity"), follows, choice)
            app.page?.close()
            if choice == "slots" { XCTAssertTrue(host.subviews.isEmpty) }
        }
    }

    func testDirectPageMeasuresMediaWithItsStateAndAvailableWidth() throws {
        let document = try LoomCompiler.compile(#"VStack { ZStack { Media("preview", state: 37).fillWidth() }.fillWidth() }.fillWidth()"#)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.platform.directPage = "slots"
        let control = NamedControl("preview")
        (control.view as? CountedView)?.isVerticallyResizable = false
        let app = LoomApplicationPage(id: "slots", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 300, height: 200), media: { _, _ in control },
                                      mediaMeasure: { element, width in
            XCTAssertEqual(element.style.image, "preview")
            XCTAssertEqual(element.style.embedState, .int(37))
            return CGSize(width: width, height: width / 2)
        }, trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        app.startSources()
        host.layoutSubtreeIfNeeded()
        XCTAssertEqual(control.view.frame.size, CGSize(width: 300, height: 150))
        host.setFrameSize(CGSize(width: 240, height: 200))
        host.layoutSubtreeIfNeeded()
        XCTAssertEqual(control.view.frame.size, CGSize(width: 240, height: 120))
    }

    func testDirectPageMountsReordersAndReleasesRealControls() throws {
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.platform.directPage = "slots"
        var made: [String: NamedControl] = [:]
        let app = LoomApplicationPage(id: "slots", document: try LoomCompiler.compile(source), context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 300, height: 200), media: { element, _ in
            let control = NamedControl(element.style.image)
            (control.view as? CountedView)?.isVerticallyResizable = false
            made[control.name] = control
            return control
        }, trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = NSWindow(contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        app.startSources()
        host.layoutSubtreeIfNeeded()
        func order() -> [String] { host.subviews.compactMap { child in made.values.first { $0.view === child }?.name } }
        XCTAssertEqual(order(), ["content", "header", "blur", "footer", "last"])
        let content = try XCTUnwrap(made["content"]?.view as? CountedView)
        XCTAssertEqual(content.frame.size, CGSize(width: 200, height: 120))
        XCTAssertTrue(window.makeFirstResponder(content))
        let moves = content.moves
        weak var header = made.removeValue(forKey: "header")
        app.set(["names": .list([.string("footer"), .string("content")]), "late": .bool(false)])
        host.layoutSubtreeIfNeeded()
        XCTAssertEqual(order(), ["footer", "content"])
        XCTAssertEqual(content.moves, moves)
        XCTAssertTrue(window.firstResponder === content)
        XCTAssertNil(header)
        XCTAssertNil(made["last"]?.view.superview)
        app.page?.close()
        XCTAssertTrue(host.subviews.isEmpty)
    }

    func testAddedRemovedAndMovedNativesKeepTheOrderWithoutBeingAddedAgain() throws {
        let stage = try Stage(try LoomCompiler.compile(source))
        defer { stage.window.close() }
        let content = try XCTUnwrap(stage.made["content"]?.view)
        XCTAssertTrue(stage.window.makeFirstResponder(content))
        let before = ["content", "header", "footer", "last"].map(stage.moves)
        stage.set("names", .list(["content", "header", "extra", "footer"].map(Value.string)))
        XCTAssertEqual(stage.order, ["content", "header", "extra", "footer", "last"])
        stage.set("names", .list(["content", "footer", "header", "extra"].map(Value.string)))
        XCTAssertEqual(stage.order, ["content", "footer", "header", "extra", "last"])
        stage.set("late", .bool(false))
        XCTAssertEqual(stage.order, ["content", "footer", "header", "extra"])
        stage.set("names", .list(["header", "content", "footer"].map(Value.string)))
        XCTAssertEqual(stage.order, ["header", "content", "footer"])
        XCTAssertEqual(["content", "header", "footer"].map(stage.moves), Array(before.prefix(3)), "views already in place are not added again")
        XCTAssertTrue(stage.window.firstResponder === content)
        XCTAssertEqual(stage.created, 6)
    }

    func testAForeignSubviewKeepsItsPlace() throws {
        let stage = try Stage(try LoomCompiler.compile(source))
        defer { stage.window.close() }
        let foreign = NSView()
        stage.host.addSubview(foreign, positioned: .below, relativeTo: nil)
        stage.set("names", .list(["footer", "content"].map(Value.string)))
        XCTAssertEqual(stage.order, ["footer", "content", "last"])
        XCTAssertTrue(stage.host.subviews.first === foreign)
    }
}
