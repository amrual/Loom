import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class CodeFieldTests: LoomUITestCase {
    func make(count: Int = 5, code: String = "", locked: Bool = false) throws -> (NSWindow, LoomMacPageView) {
        let view = try openPage("""
        state code = "\(code)"
        state locked = \(locked)
        state edits = []
        state submits = []
        VStack(spacing: 0) { CodeField(count: \(count), code: $code).frame(width: \(count * 48 + 12), height: 40).disabled(locked).id("code").accessibility("Code").onChange { edits = edits + [newValue] }.onTap { submits = submits + [code] } }.padding(20)
        """, width: 400, height: 100, trust: .app)
        let window = keepWindow(view)
        view.updateNow()
        return (window, view)
    }

    func digits(_ view: LoomMacPageView) throws -> [UInt8?] {
        let field = try XCTUnwrap(view.element(id: "code"))
        let key = try XCTUnwrap(view.read.elements.first { $0.value === field }?.key)
        var state = try XCTUnwrap(view.session.handle?.observe([.string("codeField"), .int(Int(truncatingIfNeeded: key))]))
        return try (0..<XCTUnwrap(state.count())).map { _ in
            let digit = try XCTUnwrap(state.byte())
            return digit == 255 ? nil : digit
        }
    }

    func digit(_ d: Int, _ field: LoomMacPageView) {
        fieldKey([29, 18, 19, 20, 21, 23, 22, 26, 28, 25][d], field, "\(d)")
    }

    func kinds(_ view: LoomMacPageView) -> [String] {
        guard case let .list(items) = slot(view, "edits") else { return [] }
        return items.map { item in
            guard case let .record(r) = item else { return "" }
            return r["kind"]?.text ?? ""
        }
    }

    func submits(_ view: LoomMacPageView) -> [String] {
        guard case let .list(items) = slot(view, "submits") else { return [] }
        return items.map(\.text)
    }

    func cells(_ f: LoomMacPageView) -> [CALayer] {
        func boxes(_ layer: CALayer) -> [CALayer] { layer.cornerRadius == 10 ? [layer] : (layer.sublayers ?? []).flatMap(boxes) }
        f.updateNow()
        return f.layer.map(boxes) ?? []
    }

    func shaken(_ f: LoomMacPageView) -> [Int] {
        cells(f).enumerated().filter { $0.element.superlayer?.animation(forKey: "transform.translation.x") != nil }.map(\.offset)
    }

    func testCellsUseTheLegacyGeometry() throws {
        let (_, view) = try make(count: 6, code: "12")
        XCTAssertEqual(view.element(id: "code")?.kind, .codeField)
        XCTAssertEqual(try XCTUnwrap(view.pageRect(id: "code")).size, CGSize(width: 300, height: 40))
        let c = cells(view)
        XCTAssertEqual(c.count, 6)
        XCTAssertEqual(c.map { view.content.convert($0.frame, from: $0.superlayer).minX - view.pageRect(id: "code")!.minX }, [10, 58, 106, 154, 202, 250])
        XCTAssertEqual(shaken(view), [])
        XCTAssertEqual(c[0].frame.size, CGSize(width: 40, height: 40))
        XCTAssertEqual(c[0].cornerRadius, 10)
        let digit = try XCTUnwrap(c[0].sublayers?.first?.sublayers?.first)
        XCTAssertEqual(digit.frame.minY - c[0].frame.minY, 7)
        XCTAssertEqual(digit.frame.minX - c[0].frame.minX, ((40 - digit.frame.width) / 2).rounded())
        XCTAssertNil(c[2].sublayers?.first)
        XCTAssertTrue(view.session.document.has(.codeField))
        XCTAssertTrue(view.firstTextInputResponder() === view)
    }

    func testABoundCodePutsOneDecimalDigitInEachCell() throws {
        let (_, view) = try make(code: "十2345")
        XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), "2345")
        XCTAssertEqual(try digits(view), [2, 3, 4, 5, nil])
        view.focusField(id: "code")
        fieldKey(36, view, "\r")
        XCTAssertEqual(submits(view), [])
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30 + 48 * 4, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        digit(6, view)
        XCTAssertEqual(slot(view, "code").text, "23456")
        XCTAssertEqual(submits(view), ["23456"])
    }

    func testFocusBordersTheFirstEmptyCellAndLockingClearsIt() throws {
        let (_, view) = try make(code: "12")
        XCTAssertTrue(view.focusField(id: "code"))
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 2)
        XCTAssertEqual(cells(view).map(\.borderWidth), [0, 0, 1, 0, 0])
        view.runtime.set("locked", .bool(true))
        view.updateNow()
        XCTAssertEqual(cells(view).map(\.borderWidth), [0, 0, 0, 0, 0])
    }

    func testTypingFillsCellsMovesRightAndSubmitsOnTheLastCell() throws {
        let (_, view) = try make(count: 4)
        XCTAssertTrue(view.focusField(id: "code"))
        digit(1, view)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 1)
        digit(2, view)
        digit(3, view)
        XCTAssertEqual(submits(view), [])
        digit(4, view)
        view.updateNow()
        XCTAssertEqual(slot(view, "code"), .string("1234"))
        XCTAssertEqual(kinds(view), ["type", "type", "type", "type"])
        XCTAssertEqual(submits(view), ["1234"])
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 3)
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 78, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        digit(7, view)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 2)
        XCTAssertEqual(submits(view), ["1234"])
    }

    func testLastCellMovesToTheFirstEmptyCell() throws {
        let (_, view) = try make(count: 4)
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30 + 48 * 3, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        digit(9, view)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 0)
        XCTAssertEqual(submits(view), [])
    }

    func testDeleteClearsAndMovesLeft() throws {
        let (_, view) = try make(count: 4, code: "123")
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30 + 48 * 2, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        fieldKey(51, view)
        view.updateNow()
        XCTAssertEqual(slot(view, "code"), .string("12"))
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 1)
        XCTAssertEqual(kinds(view), ["delete"])
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        fieldKey(51, view)
        fieldKey(51, view)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 0)
        view.updateNow()
        XCTAssertEqual(slot(view, "code"), .string("2"))
    }

    func testTabAndArrowsWrapAndTabFromTheLastFullCellSubmits() throws {
        let (_, view) = try make(count: 3, code: "12")
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        fieldKey(123, view)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 2)
        fieldKey(124, view)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 0)
        fieldKey(48, view)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 1)
        XCTAssertEqual(submits(view), [])
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30 + 48 * 2, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        digit(3, view)
        XCTAssertEqual(submits(view), ["123"])
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30 + 48 * 2, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        fieldKey(48, view)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 0)
        XCTAssertEqual(submits(view), ["123", "123"])
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30 + 48 * 2, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        fieldKey(48, view, "\t", .shift)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 1)
        XCTAssertEqual(submits(view), ["123", "123"])
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        fieldKey(48, view, "\t", .shift)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 2)
        XCTAssertEqual(submits(view), ["123", "123"])
    }

    func testShiftTabMovesLeftWithoutSubmitting() throws {
        let (_, view) = try make(count: 4, code: "1234")
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30 + 48 * 3, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        for expected in [2, 1, 0, 3] {
            fieldKey(48, view, "", .shift)
            XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, expected)
        }
        view.updateNow()
        XCTAssertEqual(submits(view), [])
    }

    func testReturnSubmitsOrShakesTheFirstEmptyCell() throws {
        let (_, view) = try make(count: 4, code: "12")
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        fieldKey(36, view)
        XCTAssertEqual(submits(view), [])
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 2)
        XCTAssertEqual(shaken(view), [2])
        XCTAssertNil(view.attachmentLayers(id: "code").first?.animation(forKey: "position"))
        view.runtime.set("code", .string("1234"))
        view.updateNow()
        fieldKey(36, view)
        XCTAssertEqual(submits(view), ["1234"])
    }

    func testNonDigitShakesTheCell() throws {
        let (_, view) = try make()
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        fieldKey(0, view, "a")
        XCTAssertEqual(shaken(view), [0])
        XCTAssertEqual(kinds(view), [])
    }

    func testLockedIgnoresKeys() throws {
        let (_, view) = try make(locked: true)
        view.focusField(id: "code")
        digit(5, view)
        fieldKey(36, view)
        view.updateNow()
        XCTAssertEqual(slot(view, "code"), .string(""))
        XCTAssertEqual(submits(view), [])
    }

    func testTabLeavesALockedField() throws {
        let doc = try LoomCompiler.compile("""
        VStack { CodeField(count: 4).disabled(true).frame(width: 204, height: 40).id("code"); Button("After") { } }.padding(20)
        """)
        let w = makeWindow(frame: NSRect(x: 0, y: 0, width: 400, height: 200))
        let view = openPage(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 400, height: 200), trust: .app)
        w.contentView = view
        view.updateNow()
        view.focusField(id: "code")
        XCTAssertTrue(w.firstResponder === view && view.isEditable)
        fieldKey(48, view)
        XCTAssertFalse(w.firstResponder === view && view.isEditable)
        w.close()
    }

    func testPasteFillsAndSubmitsOnce() throws {
        let (_, view) = try make(count: 5)
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        _ = view.command("paste:") { "123" }
        XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), "")
        _ = view.command("paste:") { "54321" }
        view.updateNow()
        XCTAssertEqual(slot(view, "code"), .string("54321"))
        XCTAssertEqual(kinds(view), ["paste"])
        XCTAssertEqual(submits(view), ["54321"])
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 4)
    }

    func testPasteTakesTheCodeFromAMessageWithChineseNumerals() throws {
        let (_, view) = try make(count: 5)
        let pasteboard = fieldPasteboard(self)
        pasteboard.clearContents()
        pasteboard.setString("验证码 12345，一分钟内有效", forType: .string)
        click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
        NSApp.sendAction(#selector(NSText.paste(_:)), to: view, from: nil)
        XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), "12345")
    }

    private func paste(_ items: [NSPasteboardItem], in field: LoomMacPageView) {
        let pasteboard = NSPasteboard.withUniqueName()
        LoomHostPasteboard.board = pasteboard
        defer {
            LoomHostPasteboard.board = .general
            pasteboard.releaseGlobally()
        }
        pasteboard.clearContents()
        pasteboard.writeObjects(items)
        field.paste(nil)
    }

    func testPasteTakesTheFirstItemWithDigitsOnlyWhenTheyFillTheCells() throws {
        for (texts, code) in [(["no code", "12345"], "12345"), (["12", "12345"], ""), (["123456"], ""), (["1-2-3-4-5"], "12345"), ([], "")] {
            let (_, view) = try make(count: 5)
            defer { windows.removeLast().close() }
            click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
            paste(texts.map { text in
                let item = NSPasteboardItem()
                item.setString(text, forType: .string)
                return item
            }, in: view)
            XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), code, "\(texts)")
            XCTAssertEqual(submits(view), code.isEmpty ? [] : [code], "\(texts)")
        }
    }

    func testTheClipboardIsNotReadForALockedOrBusyCode() throws {
        for state in ["locked", "busy"] {
            let doc = try LoomCompiler.compile("""
            state code = ""
            state locked = false
            state busy = false
            VStack { CodeField(count: 1, code: $code).frame(width: 60, height: 40).disabled(locked).id("code") }.busy(busy)
            """)
            let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
            let window = makeWindow(view)
            defer { window.close() }
            view.updateNow()
            let reads = PasteboardReads()
            view.focusField(id: "code")
            for (shut, count) in [(true, 0), (false, 1)] {
                view.runtime.set(state, .bool(shut))
                view.updateNow()
                let item = NSPasteboardItem()
                item.setDataProvider(reads, forTypes: [.string])
                paste([item], in: view)
                XCTAssertEqual(reads.count, count, state)
                XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), shut ? "" : "7", state)
            }
        }
    }

    func testDigitsThatComeWhileThePageDrawsArriveInOrder() throws {
        let images = ImagesAskedWhileDrawing()
        let view = openPage(document: try LoomCompiler.compile("""
        state code = ""
        state pictured = false
        state submits = []
        VStack { CodeField(count: 4, code: $code).frame(width: 204, height: 40).id("code").onTap { submits = submits + [code] }; if pictured { Image("peer:1").frame(width: 20, height: 20) } }
        """), frame: NSRect(x: 0, y: 0, width: 300, height: 100), images: images)
        let window = makeWindow(view)
        defer { window.close() }
        view.updateNow()
        var early: String?
        images.asked = {
            view.focusField(id: "code")
            self.digit(1, view)
            self.digit(2, view)
            early = view.runtime.value(of: "code")?.text
        }
        view.runtime.set("pictured", .bool(true))
        view.updateNow()
        view.updateNow()
        XCTAssertEqual(early, "")
        XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), "12")
        view.send([.int(16), .int(-1)])
        digit(3, view)
        digit(4, view)
        XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), "1234")
        XCTAssertEqual(submits(view), ["1234"])
    }

    func testASecretCodeIsForgottenWhenItsHostClearsItOrItsFieldGoes() throws {
        for shut in ["", "hidden", "gone"] {
            let doc = try LoomCompiler.compile("""
            state hidden = false
            state gone = false
            VStack { if !gone { CodeField(count: 4).secretField("pin").hidden(hidden).frame(width: 204, height: 40).id("code") } }
            """)
            let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
            let window = makeWindow(view)
            defer { window.close() }
            view.updateNow()
            click(view, CGPoint(x: try XCTUnwrap(view.pageRect(id: "code")).minX + 30, y: try XCTUnwrap(view.pageRect(id: "code")).midY))
            digit(1, view)
            digit(2, view)
            XCTAssertEqual(view.secretField("pin").text, "12")
            if shut.isEmpty {
                view.secretField("pin").clear()
                XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 0)
            } else {
                view.runtime.set(shut, .bool(true))
                view.updateNow()
                XCTAssertEqual(view.secretField("pin").text, "", shut)
                view.runtime.set(shut, .bool(false))
                view.updateNow()
            }
            XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), "", shut)
            XCTAssertEqual(view.secretField("pin").text, "", shut)
        }
    }

    func testAWindowFreedWithAFocusedCodeKeepsTheCodeOnly() throws {
        let doc = try LoomCompiler.compile("""
        state code = ""
        state count = 0
        VStack { Text("\\(count)"); CodeField(count: 4, code: $code).frame(width: 204, height: 40).id("code") }
        """)
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        weak var freed: NSWindow?
        try autoreleasepool {
            let window = NSWindow(contentRect: view.frame, styleMask: .titled, backing: .buffered, defer: true)
            window.isReleasedWhenClosed = false
            window.contentView?.addSubview(view)
            freed = window
            view.updateNow()
            view.focusField(id: "code")
            digit(1, view)
            view.runtime.set("count", .int(1))
        }
        XCTAssertNil(freed)
        view.updateNow()
        XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), "1")
        XCTAssertNil(cells(view).firstIndex { $0.borderWidth == 1 })
    }

    func testTheBindingClearsAndFillsTheCells() throws {
        let (_, view) = try make(count: 4, code: "1234")
        XCTAssertTrue(view.focusField(id: "code"))
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 3)
        view.runtime.set("code", .string(""))
        view.updateNow()
        XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), "")
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 0)
        view.runtime.set("code", .string("98"))
        view.updateNow()
        XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), "98")
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 2)
        XCTAssertEqual(kinds(view), [])
    }

    func testShakeMovesTheWholeField() throws {
        let (_, view) = try make()
        view.shake(id: "code", silent: false)
        let a = try XCTUnwrap(view.attachmentLayers(id: "code").first?.animation(forKey: "position") as? CABasicAnimation)
        XCTAssertEqual(a.duration, 0.04)
        XCTAssertEqual(a.repeatCount, 4)
        XCTAssertTrue(a.autoreverses)
        view.shake(id: "code", silent: true)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 0)
        XCTAssertEqual(shaken(view), [0])
    }

    func testVoiceOverCells() throws {
        let (_, view) = try make(count: 3, code: "7")
        let group = try XCTUnwrap(view.accessibilityChildren()?.compactMap { $0 as? LoomAccessibilityElement }.first { $0.accessibilityRole() == .group })
        XCTAssertEqual(group.accessibilityLabel(), "Code")
        XCTAssertEqual(group.accessibilityRole(), .group)
        XCTAssertEqual(group.accessibilityValue() as? String, "7")
        XCTAssertTrue((view.accessibilityChildren() ?? []).contains { ($0 as AnyObject) === group })
        let children = try XCTUnwrap(group.accessibilityChildren() as? [NSAccessibilityElement])
        XCTAssertEqual(children.count, 3)
        XCTAssertEqual(children[0].accessibilityRole(), .textField)
        XCTAssertEqual(children[0].accessibilityLabel(), "Digit 1 of 3")
        XCTAssertEqual(children[0].accessibilityValue() as? String, "7")
        XCTAssertEqual(children[1].accessibilityValue() as? String, "")
    }


    func testAClickOnACellFocusesItAndAClickBetweenCellsDoesNot() throws {
        let (w, view) = try make(count: 4, code: "12")
        w.setFrameOrigin(NSPoint(x: -10000, y: -10000))
        w.orderFrontRegardless()
        XCTAssertTrue(view.subviews.isEmpty)
        let frames = cells(view).map { view.content.convert($0.bounds, from: $0) }
        XCTAssertEqual(frames.count, 4)
        let gap = CGPoint(x: frames[0].maxX + 4, y: frames[0].midY)
        click(view.convert(gap, to: nil), w)
        XCTAssertFalse(w.firstResponder === view && view.isEditable)
        click(view.convert(CGPoint(x: frames[3].midX, y: frames[3].midY), to: nil), w)
        XCTAssertTrue(w.firstResponder === view && view.isEditable)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 3)
        XCTAssertTrue(view.session.document.has(.codeField) && view.isEditable)
        XCTAssertTrue(view.acceptsFirstResponder)
        XCTAssertEqual(view.focusedFieldId, nil)
        click(view.convert(CGPoint(x: frames[1].midX, y: frames[1].midY), to: nil), w)
        XCTAssertEqual(cells(view).firstIndex { $0.borderWidth == 1 }, 1)
        XCTAssertEqual(cells(view).map(\.borderWidth), [0, 1, 0, 0])
        XCTAssertTrue(view.acceptsFirstMouse(for: NSEvent.mouseEvent(with: .leftMouseDown, location: view.convert(CGPoint(x: frames[0].midX, y: frames[0].midY), to: nil), modifierFlags: [], timestamp: 0, windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)))
    }

    func testTheFocusedCellTakesPasteAndPassesCommandKeysOn() throws {
        let (w, view) = try make(count: 4)
        XCTAssertTrue(view.focusField(id: "code"))
        XCTAssertTrue(view.responds(to: #selector(NSText.paste(_:))))
        XCTAssertTrue(w.firstResponder === view)
        fieldKey(9, view, "v", .command)
        digit(4, view)
        XCTAssertEqual(try digits(view).compactMap { $0.map(String.init) }.joined(), "4")
    }

    func testRemovingTheFieldDropsItsFocusAndItsSecretBinding() throws {
        let doc = try LoomCompiler.compile("""
        state shown = true
        VStack { if shown { CodeField(count: 4).secretField("c").frame(width: 204, height: 40).id("code") } }
        """)
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        defer { window.close() }
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        window.contentView = view
        view.updateNow()
        let secret = view.secretField("c")
        XCTAssertTrue(secret.isAttached)
        XCTAssertTrue(secret.focus())
        digit(3, view)
        XCTAssertEqual(secret.text, "3")
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        XCTAssertFalse(window.firstResponder === view && view.isEditable)
        XCTAssertFalse(secret.isAttached)
        XCTAssertEqual(secret.text, "")
        view.runtime.set("shown", .bool(true))
        view.updateNow()
        XCTAssertTrue(secret.isAttached)
        XCTAssertEqual(secret.text, "")
    }
}
