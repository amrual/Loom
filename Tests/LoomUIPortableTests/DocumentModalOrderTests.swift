#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class DocumentModalOrderTests: HeldMotionTestCase {
    private typealias Modal = LoomDocumentModal

    static let chrome = """
    state modal = nil
    state footer = nil
    state requested = nil
    state bw = 0
    state bh = 0
    state line = 0
    state done = "chrome"
    state moveBox = true
    state turn = 0
    state moves = nil
    on present(steps, layer) {
        emit("present")
        moves = ["done": done]
        turn = turn + 1
    }
    on dismiss(kind, layer) {
        emit("dismiss")
        moves = ["done": done]
        turn = turn + 1
    }
    ZStack {
        ZStack(alignment: .topLeading) {
            Spacer().frame(width: requested[0], height: requested[1]).id("modal.page")
            Media("modal:content").frame(width: requested[0], height: requested[1]).id("modal.content")
        }.border("#00000080", width: line).id("modal.container")
        if moveBox {
            Spacer().frame(width: 0, height: 0).keyframes(opacity: moves == nil ? [] : [1, 0], duration: 0.8, curve: "linear", restart: turn).id("modal.motion.box")
        }
        Spacer().frame(width: 0, height: 0).keyframes(opacity: moves == nil ? [] : [1, 0], duration: 0.2, curve: "linear", restart: turn).id("modal.motion.chrome")
    }.frame(width: bw, height: bh)
    """

    private let window = LoomViewWindow(size: CGSize(width: 800, height: 600))
    private var sheet: TestSheet!
    private var keys = LoomDocumentModal.Bindings()
    private var events: [String] = []
    private var reacts: [String: () -> Void] = [:]
    private var observer: NSObjectProtocol?

    override func setUpWithError() throws {
        sheet = TestSheet(try LoomCompiler.compile(Self.chrome))
        window.onFocusChange = { [unowned self] in note($0 == nil ? "focus nothing" : "focus page") }
        observer = NotificationCenter.default.addObserver(forName: Modal.stackDidChange, object: nil, queue: nil) { [unowned self] _ in
            note("stack \(Modal.presented.count)")
        }
        Modal.host.bind = { [unowned self] _, _, keys, _ in
            self.keys = keys
            note(keys.closingPress == nil ? "bind" : "bind closing")
        }
        Modal.host.unbind = { [unowned self] _, _ in note("unbind") }
        Modal.host.prepare = { [unowned self] _, attach in
            attach()
            note("place")
            return { [unowned self] in note("reveal") }
        }
    }

    override func tearDown() {
        reacts = [:]
        observer.map(NotificationCenter.default.removeObserver)
        window.onFocusChange = nil
        Modal.host = .init()
        TestSheet.closeAll()
        super.tearDown()
    }

    private func note(_ event: String) {
        events.append(event)
        reacts[event]?()
    }

    private func taken() -> [String] {
        defer { events = [] }
        return events
    }

    @discardableResult
    private func open(_ facts: LoomRecord = [:], state: [String: Value] = [:], from source: LoomHostView? = nil) -> TestSheet {
        sheet = TestSheet(sheet.document, facts, state: state)
        sheet.heard = { [unowned self] in note($0) }
        LoomModalMorphContext.withSource(host: source) { sheet.open(in: window) }
        sheet.view.onEmit = { [unowned self, route = sheet.view.onEmit] in
            if $0 == "dismiss" { note($0) }
            route?($0, $1)
        }
        return sheet
    }

    func testASheetOpensAndClosesInOrder() {
        let sheet = open(["wait": true])
        XCTAssertEqual(taken(), ["opens", "bind", "stack 1"])
        sheet.set(["modal": [:]])
        XCTAssertEqual(taken(), ["appears", "place", "focus page", "reveal", "present"])
        pass(0)
        pass(0.1)
        XCTAssertEqual(taken(), [])
        pass(0.2)
        XCTAssertEqual(taken(), ["appeared"])
        sheet.close()
        XCTAssertEqual(taken(), ["unbind", "bind closing", "closes", "stack 0", "dismiss"])
        pass(0)
        pass(0.3)
        XCTAssertEqual(taken(), ["focus nothing", "unbind", "closed"])
        XCTAssertNil(sheet.view?.superview)

        let field = LoomHostView(frame: .zero)
        window.root.addSubview(field)
        window.makeFirstResponder(field)
        _ = taken()
        open(["animated": false, "focus": false])
        XCTAssertEqual(taken(), ["opens", "bind", "stack 1", "appears", "place", "focus nothing", "appeared", "reveal"])
    }

    func testASheetThatIsReadyAgainIsPresentedOnce() {
        let sheet = open(["animated": false, "wait": true])
        _ = taken()
        reacts["appears"] = { sheet.view.runtime.set("line", .int(1)) }
        for _ in 1...2 { sheet.set(["modal": ["animated": false]]) }
        XCTAssertEqual(taken(), ["appears", "place", "focus page", "appeared", "reveal"])
    }

    func testASheetClosedBeforeItIsReadyIsNeverPresented() {
        let sheet = open(["wait": true]), view = sheet.view
        _ = taken()
        sheet.close(["animated": false])
        XCTAssertEqual(taken(), ["unbind", "bind closing", "closes", "stack 0"])
        sheet.set(["modal": [:]])
        sheet.close()
        XCTAssertEqual(taken(), [])
        awaitMain()
        XCTAssertEqual(taken(), ["unbind", "closed"])
        XCTAssertNil(view?.superview)
    }

    func testASheetClosedWhileItIsPresentedLetsGoOfThePageOnce() {
        let sheet = open(["animated": false, "wait": true])
        _ = taken()
        reacts["appeared"] = { sheet.page?.close() }
        sheet.set(["modal": ["animated": false]])
        XCTAssertEqual(taken(), ["appears", "place", "focus page", "appeared", "unbind", "bind closing", "closes", "stack 0", "reveal"])
        sheet.close()
        XCTAssertEqual(taken(), [])
        awaitMain()
        XCTAssertEqual(taken(), ["focus nothing", "unbind", "closed"])
        XCTAssertTrue(sheet.isClosed)
    }

    func testASheetIsClosedOnceWhoeverAsksAgain() {
        let sheet = open()
        _ = taken()
        for event in ["unbind", "closes", "stack 0"] { reacts[event] = { sheet.page?.close() } }
        sheet.close()
        XCTAssertEqual(taken(), ["unbind", "bind closing", "closes", "stack 0", "dismiss"])
        keys.closingPress?()
        XCTAssertEqual(taken(), ["focus nothing", "unbind", "closed"])
    }

    func testASheetNobodyHoldsLeavesTheStackAndItsKeysPassEverythingOn() {
        weak var root: LoomView?
        open(["redirects": true])
        root = sheet.view
        _ = taken()
        sheet = TestSheet(sheet.document)
        XCTAssertEqual(taken(), ["stack 0", "focus nothing"])
        XCTAssertNil(root)
        XCTAssertEqual([keys.any, keys.pointer, keys.escape, keys.enter].map { $0?() }, [.rejected, .rejected, .invokeNext, .invokeNext])
    }

    func testASheetLeavesWhenTheMotionItNamesEnds() {
        for (done, waits) in [("chrome", 0.1), ("box", 0.7), ("content", nil), ("nothing", nil)] as [(String, Double?)] {
            let sheet = open(["animated": false], state: ["done": .string(done)])
            sheet.close(["animated": true])
            if let waits {
                pass(0)
                pass(waits)
                XCTAssertFalse(sheet.isClosed, done)
                pass(0.2)
            }
            XCTAssertTrue(sheet.isClosed, done)
        }
    }

    func testASheetLeavesOnceWithoutWaitingForABoxThatDidNotMove() {
        let sheet = open(["animated": false], state: ["done": "box", "moveBox": false]), view = sheet.view
        _ = taken()
        sheet.close(["animated": true])
        XCTAssertTrue(sheet.isClosed)
        XCTAssertNil(view?.superview)
        XCTAssertEqual(taken(), ["unbind", "bind closing", "closes", "stack 0", "dismiss", "focus nothing", "unbind", "closed"])
        pass(0)
        pass(1)
        XCTAssertEqual(taken(), [])
    }

    func testASheetOpensUnderAnOverlayThenUnderAFloatingView() {
        let bar = LoomHostView(frame: CGRect(x: 0, y: 0, width: 800, height: 40))
        window.root.addSubview(bar)
        Modal.host.floatsAbove = { $0 === bar }
        let sheets = [false, true, false, true].map { open(["animated": false, "overlay": .bool($0)]) }, roots = sheets.map { $0.view as LoomHostView }
        XCTAssertEqual(window.root.subviews.map(ObjectIdentifier.init), [roots[0], bar, roots[2], roots[1], roots[3]].map(ObjectIdentifier.init))
    }

    func testReleasingAWindowClearsItsLayersAndKeepsTheOtherWindow() throws {
        let first = open(["animated": false])
        let bar = LoomHostView(frame: .zero)
        Modal.host.floatsAbove = { $0 === bar }
        weak var released: LoomViewWindow?
        func openChild() -> Value {
            let child = LoomViewWindow(size: window.root.bounds.size)
            released = child
            child.root.addSubview(bar)
            let id = child.modals.id
            do {
                let sheet = TestSheet(first.document, ["animated": false])
                sheet.open(in: child)
                let state = window.modals.ask("state", [id, .int(0)])
                XCTAssertEqual(state["active"], .list([sheet.sheet.identity]))
            }
            XCTAssertEqual(window.modals.ask("state", [id, .int(0)])["layers"]?.asList?.count, 1)
            return id
        }
        let id = openChild()
        XCTAssertNil(released)
        XCTAssertEqual(window.modals.ask("state", [id, .int(0)])["layers"], .list([]))
        XCTAssertEqual(window.modals.ask("state", [window.modals.id, .int(0)])["active"], .list([first.sheet.identity]))
        XCTAssertEqual(TestSheet.presented.map(ObjectIdentifier.init), [ObjectIdentifier(first)])
    }

    func testOnlyAVisibleBorderIsGivenToTheMotion() {
        let source = LoomHostView(frame: CGRect(x: 40, y: 500, width: 80, height: 30))
        window.root.addSubview(source)
        var widths: [CGFloat] = []
        Modal.host.morph = { widths.append($0.borderWidth); return nil }
        for line in [1.5, 0] { open(state: ["line": .double(line)], from: source) }
        XCTAssertEqual(widths, [1.5, 0])
    }
}
#endif
