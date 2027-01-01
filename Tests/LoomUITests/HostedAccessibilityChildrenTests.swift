import AppKit
import LoomCompiler
import LoomCore
import LoomUI
import XCTest

final class HostedAccessibilityChildrenTests: XCTestCase {
    func testHostOrderOverridesNativeEnumerationAndCanDeferToIt() throws {
        _ = NSApplication.shared
        let frame = NSRect(x: 0, y: 0, width: 240, height: 160)
        let view = LoomView(document: Document(nodes: [Node(kind: .group)]), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        defer { window.close() }
        view.usesAppKitAccessibility = true

        let history = NSButton(frame: NSRect(x: 20, y: 20, width: 110, height: 30))
        let toolbar = NSButton(frame: NSRect(x: 20, y: 70, width: 110, height: 30))
        history.title = "History"
        toolbar.title = "Toolbar"
        view.addSubview(history)
        view.addSubview(toolbar)
        let nativeLabels = labels(view.accessibilityChildren())
        XCTAssertEqual(Set(nativeLabels), ["History", "Toolbar"])

        let rect = toolbar.accessibilityFrame()
        let point = NSPoint(x: rect.midX, y: rect.midY)
        let nativeHit = view.accessibilityHitTest(point)
        let ordered = NSAccessibility.unignoredChildren(from: [toolbar, history])
        view.hostAccessibilityChildren = { _ in ordered }
        XCTAssertEqual(labels(view.accessibilityChildren()), ["Toolbar", "History"])
        XCTAssertTrue((view.accessibilityHitTest(point) as AnyObject?) === (nativeHit as AnyObject?))
        view.hostAccessibilityChildren = { _ in nil }; XCTAssertNil(view.accessibilityChildren())
        view.hostAccessibilityChildren = { _ in [] }
        XCTAssertEqual(view.accessibilityChildren()?.count, 0)
        view.hostAccessibilityChildren = { fallback in fallback().map { Array($0.reversed()) } }
        XCTAssertEqual(labels(view.accessibilityChildren()), Array(nativeLabels.reversed()))
        view.hostAccessibilityChildren = { fallback in fallback() }
        XCTAssertEqual(labels(view.accessibilityChildren()), nativeLabels)
    }

    func testHostParentCanRetainReplaceOrSuppressTheNativeParent() throws {
        _ = NSApplication.shared
        let frame = NSRect(x: 0, y: 0, width: 240, height: 160)
        let view = LoomView(document: Document(nodes: [Node(kind: .group)]), frame: frame, trust: .app)
        view.usesAppKitAccessibility = true
        let window = makeWindow(frame: frame)
        defer { window.close() }
        let parent = NSBox(frame: frame)
        parent.setAccessibilityElement(true)
        window.contentView = parent
        parent.addSubview(view)
        let native = try XCTUnwrap(view.accessibilityParent()) as AnyObject
        view.hostAccessibilityParent = { fallback in fallback() }
        XCTAssertTrue((view.accessibilityParent() as AnyObject?) === native)
        view.hostAccessibilityParent = { _ in parent }
        XCTAssertTrue((view.accessibilityParent() as AnyObject?) === parent)
        view.hostAccessibilityParent = { _ in nil }
        XCTAssertNil(view.accessibilityParent())
        view.hostAccessibilityParent = nil
        XCTAssertTrue((view.accessibilityParent() as AnyObject?) === native)
    }

    func testAHostAnswersForTheSpeechOfADirectPageAndKeepsItsOwnersThere() {
        let view = editorPage(CGRect(x: 0, y: 0, width: 240, height: 160)), press = #selector(NSAccessibilityProtocol.accessibilityPerformPress)
        let menu = #selector(NSAccessibilityProtocol.accessibilityPerformShowMenu)
        var actions: [String] = []
        XCTAssertFalse(view.accessibilityPerformPress())
        view.hostAccessibilityActions = [press: { actions.append("press"); return true }, menu: { actions.append("menu"); return true }]
        XCTAssertTrue(view.isAccessibilitySelectorAllowed(press))
        XCTAssertTrue(view.accessibilityPerformPress())
        XCTAssertTrue(view.accessibilityPerformShowMenu())
        XCTAssertEqual(actions, ["press", "menu"])
        view.hostAccessibilityActions = [:]
        XCTAssertFalse(view.accessibilityPerformPress())
        weak var released: NSObject?
        autoreleasepool {
            let owner = NSObject()
            released = owner
            view.companions[ObjectIdentifier(NSObject.self)] = owner
        }
        XCTAssertNotNil(released)
        view.companions = [:]
        XCTAssertNil(released)
        var emitted: [String] = []
        let doc = try? LoomCompiler.compile(#"Text("x").onLink { target in emit("opened", [target]) }.id("shell")"#)
        if let doc {
            let direct = LoomView.openPage(id: "direct.test", document: doc, frame: CGRect(x: 0, y: 0, width: 120, height: 40), trust: .app)
            XCTAssertFalse(direct is LoomView)
            direct.onEmit = { name, args in if name == "opened", let s = args.first?.asString { emitted.append(s) } }
            XCTAssertTrue(direct.dispatchLink("https://t.me", id: "shell", directInput: true))
            XCTAssertEqual(emitted, ["https://t.me"])
            let child = NSButton(frame: CGRect(x: 0, y: 0, width: 60, height: 24)); child.title = "Native"; direct.addSubview(child)
            direct.usesAppKitAccessibility = true
            XCTAssertEqual(labels(direct.accessibilityChildren()), ["Native"])
            direct.hostAccessibilityChildren = { _ in nil }; XCTAssertNil(direct.accessibilityChildren())
            direct.hostAccessibilityChildren = { $0() }; XCTAssertEqual(labels(direct.accessibilityChildren()), ["Native"])
        }
    }

    func testDirectHostCanExposeItsRowAndGiveNativeChildrenAccessibilityHitPriority() throws {
        _ = NSApplication.shared
        let frame = CGRect(x: 0, y: 0, width: 240, height: 160)
        let view = LoomView(document: Document(nodes: [Node(kind: .group)]), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        defer { window.close() }
        let body = NSButton(frame: CGRect(x: 20, y: 20, width: 110, height: 30))
        body.title = "Editable body"
        view.addSubview(body)
        XCTAssertFalse(view.isAccessibilityElement())
        view.hostAccessibilityIsElement = { true }
        view.setAccessibilityRole(.group)
        view.setAccessibilityLabel("Preview")
        XCTAssertTrue(view.isAccessibilityElement())
        XCTAssertEqual(view.accessibilityRole(), .group)
        XCTAssertEqual(view.accessibilityLabel(), "Preview")
        var actions = 0
        view.hostAccessibilityActions = [#selector(NSAccessibilityProtocol.accessibilityPerformPress): {
            actions += 1
            return true
        }]
        XCTAssertTrue(view.accessibilityPerformPress())
        XCTAssertEqual(actions, 1)
        view.hostAccessibilityActions = [:]
        XCTAssertFalse(view.accessibilityPerformPress())

        let bodyFrame = body.accessibilityFrame()
        let point = CGPoint(x: bodyFrame.midX, y: bodyFrame.midY)
        let nativeHit = body.accessibilityHitTest(point)
        let defaultHit = view.accessibilityHitTest(point)
        view.hostAccessibilityHitTest = { observed, fallback in
            XCTAssertEqual(observed, point)
            XCTAssertIdentical(fallback() as AnyObject?, defaultHit as AnyObject?)
            return body.accessibilityHitTest(observed)
        }
        XCTAssertIdentical(view.accessibilityHitTest(point) as AnyObject?, nativeHit as AnyObject?)
        view.hostAccessibilityHitTest = { _, _ in nil }
        XCTAssertNil(view.accessibilityHitTest(point))
        view.hostAccessibilityHitTest = nil
        XCTAssertIdentical(view.accessibilityHitTest(point) as AnyObject?, defaultHit as AnyObject?)
    }

    private func labels(_ children: [Any]?) -> [String] {
        (children ?? []).compactMap {
            guard let element = $0 as? NSAccessibilityProtocol else { return nil }
            return element.accessibilityLabel() ?? element.accessibilityTitle()
        }
    }
}
