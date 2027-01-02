import AppKit
import XCTest
@testable import LoomCore
import LoomCompiler
@testable import LoomUI

#if DEBUG
final class LiveReloadHostDataTests: LoomUITestCase {
    private final class Session {
        var push: ((Value) -> Void)?
        var live = false
        var rows: [Value] = []
        func publish() { push?(.record(["giftRows": .list(rows)])) }
    }

    private func libraries(_ session: Session) -> LoomLibraries {
        let l = LoomLibraries([LoomLibrary(name: "probe", summary: "Test probe.", functions: [
            LoomFunction("state", kind: .source, access: .app, summary: "Session data."),
        ])])
        l.implementSource("probe.state") { [weak session] _, _, push in
            guard let session else { return {} }
            session.push = push
            push(.record(["giftRows": .list(session.rows)]))
            guard !session.live else { return { [weak session] in session?.push = nil } }
            session.live = true
            return { [weak session] in
                session?.push = nil
                session?.live = false
            }
        }
        return l
    }

    private func document(_ title: String, _ session: Session) throws -> Document {
        let source = """
        import probe
        state data = ["giftRows": []] from probe.state()
        VStack(spacing: 0) {
            Text("\(title)")
            if count(data.giftRows) == 0 { Text("no gifts") }
            for row in data.giftRows key row { Text("gift \\(row)") }
        }
        """
        return try Document(data: LoomCompiler.compile(source, libraries: libraries(session), trust: .app).encoded())
    }

    func testAppearanceSwapPreservesDraftSelectionAndScrollOffsets() throws {
        func screen(_ title: String) throws -> Document {
            try LoomCompiler.compile("""
            state draft = ""
            VStack(spacing: 0) {
                Text("\(title)")
                TextField("Draft", text: $draft).frame(width: 220, height: 30).id("draft")
                ScrollView { Text("First").frame(height: 900) }.frame(width: 220, height: 100).id("first")
                ScrollView { Text("Second").frame(height: 600) }.frame(width: 220, height: 100).id("second")
            }
            """)
        }
        let view = openPage(document: try screen("Old"), initialState: ["draft": .string("unsent message")], frame: NSRect(x: 0, y: 0, width: 320, height: 300))
        let window = keepWindow(view, style: [.titled])
        view.updateNow()
        XCTAssertTrue(view.focusField(id: "draft"))
        let selection = NSRange(location: 1, length: 4)
        try XCTUnwrap(window.firstResponder as? NSText).selectedRange = selection
        view.scroll(try XCTUnwrap(view.scrollElement(id: "first")), by: 125)
        view.scroll(try XCTUnwrap(view.scrollElement(id: "second")), by: 80)
        let next = try screen("New")
        LoomMacPageView.replaceAppearance { view.reload(context: LoomUIContext(theme: .dark, localize: { $0 }), document: next) }
        XCTAssertEqual(view.scrollElement(id: "first")?.scrollOffset.y, 125)
        XCTAssertEqual(view.scrollElement(id: "second")?.scrollOffset.y, 80)
        let editor = try XCTUnwrap(window.firstResponder as? NSText)
        XCTAssertEqual(editor.string, "unsent message")
        XCTAssertEqual(editor.selectedRange, selection)
    }

    func testAppearanceSwapPreservesHorizontalScrollOffsets() throws {
        func screen(_ title: String) throws -> Document {
            try LoomCompiler.compile("""
            VStack(spacing: 0) {
                Text("\(title)")
                ScrollView(.horizontal) { Rect().frame(width: 900, height: 40) }.frame(width: 220, height: 40).id("strip")
            }
            """)
        }
        for (direction, distance, expected) in [(NSUserInterfaceLayoutDirection.leftToRight, Int32(70), CGFloat(70)), (.rightToLeft, -680, 0)] {
            let view = openPage(document: try screen("Old"), frame: NSRect(x: 0, y: 0, width: 320, height: 300))
            view.userInterfaceLayoutDirection = direction
            keepWindow(view, style: [.titled])
            view.updateNow()
            let frame = try XCTUnwrap(view.element(id: "strip")).frame
            view.scrollWheel(with: wheel(dx: -distance), at: CGPoint(x: frame.midX, y: frame.midY))
            XCTAssertEqual(view.element(id: "strip")?.scrollOffset.x, expected)
            let next = try screen("New")
            LoomMacPageView.replaceAppearance { view.reload(context: LoomUIContext(theme: .dark, localize: { $0 }), document: next) }
            XCTAssertEqual(view.element(id: "strip")?.scrollOffset.x, expected)
        }
    }

    func testLiveSwapKeepsHostPublishedListAndUpdates() throws {
        let session = Session()
        let libs = libraries(session)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libs
        let view = openPage(document: try document("Old", session), context: context, frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: .app)
        shown(view)
        session.rows = [.string("a"), .string("b")]
        session.publish()
        view.updateNow()
        XCTAssertTrue(texts(view).contains("gift a"))

        autoreleasepool { view.reload(context: context, document: try! document("New", session)) }
        view.updateNow()
        XCTAssertTrue(texts(view).contains("New"))
        XCTAssertTrue(texts(view).contains("gift a"), "\(texts(view))")
        XCTAssertFalse(texts(view).contains("no gifts"))

        XCTAssertNotNil(session.push, "the new runtime must stay subscribed after the swap")
        session.rows = [.string("c")]
        session.publish()
        view.updateNow()
        XCTAssertTrue(texts(view).contains("gift c"), "\(texts(view))")
    }
}
#endif
