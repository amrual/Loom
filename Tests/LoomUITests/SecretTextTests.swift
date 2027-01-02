import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class SecretTextTests: LoomUITestCase {
    private let source = """
    state shown = ""
    state pasted = []
    VStack(alignment: .leading) {
        Text("").secretText("phrase.0").id("word")
        Text("plain").id("plain")
        TextField("Secret").secretField("field").id("secretField").frame(width: 200, height: 20)
        TextField("Open").id("openField").frame(width: 200, height: 20)
    }.padding(20)
    on paste(id, text) { pasted = pasted + [text] }
    """

    private func make(_ source: String, secret: String? = nil) throws -> LoomMacPageView {
        let view = try openPage(source, width: 400, height: 200, trust: .app)
        keepWindow(view)
        if let secret {
            view.setSecretText(secret, for: "phrase.0")
            view.updateNow()
        }
        return view
    }

    private func box(_ view: LoomMacPageView, _ id: String) throws -> TextBox? {
        view.text.box(try XCTUnwrap(view.element(id: id)), maxWidth: view.bounds.width)
    }

    func testTheHostTextLaysOutAndRedrawsWithoutEnteringTheDocument() throws {
        let view = try make(source, secret: "abandon")
        XCTAssertEqual(try box(view, "word")?.string as String?, "abandon")
        let width = try XCTUnwrap(view.element(id: "word")).frame.width
        XCTAssertGreaterThan(width, 0)
        view.setSecretText("ability", for: "phrase.0")
        view.updateNow()
        XCTAssertEqual(try box(view, "word")?.string as String?, "ability")
        view.setSecretText(nil, for: "phrase.0")
        view.updateNow()
        XCTAssertEqual(try box(view, "word")?.string as String?, "")
        XCTAssertLessThan(try XCTUnwrap(view.element(id: "word")).frame.width, width)
    }

    func testTheTextSetAfterTheViewShowedReplacesAnEmptyOne() throws {
        let view = try make(source)
        view.updateNow()
        let empty = try XCTUnwrap(view.element(id: "word")).frame.width
        view.setSecretText("zoo", for: "phrase.0")
        view.updateNow()
        XCTAssertEqual(try box(view, "word")?.string as String?, "zoo")
        XCTAssertGreaterThan(try XCTUnwrap(view.element(id: "word")).frame.width, empty)
    }

    func testNoStateValueNorTheEncodedDocumentHoldsTheText() throws {
        let view = try make(source, secret: "abandon")
        let state = view.runtime.document.state.map { "\($0.name)=\(String(describing: view.runtime.value(of: $0.name)))" }.joined(separator: "\n")
        XCTAssertFalse(state.contains("abandon"))
        XCTAssertEqual(try XCTUnwrap(view.element(id: "word")).style.text, "")
        XCTAssertNil(view.runtime.document.encoded().range(of: Data("abandon".utf8)))
    }

    func testTheAgentTreeShowsASecureViewWithoutText() throws {
        let view = try make(source, secret: "abandon")
        let items = view.agentTree(limit: 40)
        let word = items.first { ($0["id"] as? String) == "word" }
        XCTAssertEqual(word?["secure"] as? Bool, true)
        XCTAssertNil(word?["text"])
        XCTAssertFalse(items.contains { ($0["text"] as? String)?.contains("abandon") == true })
        XCTAssertNil(view.findTappable("abandon"))
    }

    func testAViewsWithoutTheModifierKeepTheirText() throws {
        let view = try make(source, secret: "abandon")
        XCTAssertEqual(try box(view, "plain")?.string as String?, "plain")
        XCTAssertEqual(try XCTUnwrap(view.element(id: "plain")).style.secretText, "")
        XCTAssertEqual(try XCTUnwrap(view.element(id: "word")).style.secretText, "phrase.0")
    }

    func testTheSecretTextIsKeptOutOfTheSharedTextCache() throws {
        let view = try make("Text(\"\").secretText(\"phrase.0\").id(\"word\")")
        let before = LoomSharedTextBoxes.shared.count
        view.setSecretText("abandon-secret-word", for: "phrase.0")
        view.updateNow()
        let key = view.text.box(try XCTUnwrap(view.element(id: "word")), maxWidth: 400).key
        XCTAssertTrue(key.secret)
        XCTAssertTrue(view.text.cachedBoxes(key, \.isEmpty))
        XCTAssertEqual(LoomSharedTextBoxes.shared.count, before)
    }

    func testThePasteHandlerGetsNoTextWhileASecretFieldHasTheKeyboard() throws {
        let view = try make(source)
        view.updateNow()
        XCTAssertTrue(view.focusField(id: "secretField"))
        XCTAssertTrue(view.paste("abandon ability"))
        XCTAssertTrue(view.focusField(id: "openField"))
        XCTAssertTrue(view.paste("able"))
        XCTAssertEqual(view.runtime.value(of: "pasted"), .list([.string(""), .string("able")]))
    }

    func testAFormatDrawsVisibleDocumentTextAroundTheSecret() throws {
        let view = try make("""
        state position = 2
        VStack(alignment: .leading) {
            Text("").secretText("phrase.0", format: str(position) + ". %@").id("chip")
        }
        """)
        view.updateNow()
        XCTAssertEqual(try box(view, "chip")?.string as String?, "")
        view.setSecretText("abandon", for: "phrase.0")
        view.updateNow()
        XCTAssertEqual(try box(view, "chip")?.string as String?, "2. abandon")
        XCTAssertEqual(try box(view, "chip")?.key.secret, true)
        view.runtime.set("position", .int(3))
        view.updateNow()
        XCTAssertEqual(try box(view, "chip")?.string as String?, "3. abandon")
        let chip = try XCTUnwrap(view.element(id: "chip"))
        XCTAssertEqual(chip.style.text, "")
        XCTAssertEqual(chip.style.secretFormat, "3. %@")
        let state = view.runtime.document.state.map { "\($0.name)=\(String(describing: view.runtime.value(of: $0.name)))" }.joined(separator: "\n")
        XCTAssertFalse(state.contains("abandon"))
        let items = view.agentTree(limit: 40)
        XCTAssertEqual(items.first { ($0["id"] as? String) == "chip" }?["secure"] as? Bool, true)
        XCTAssertFalse(items.contains { ($0["text"] as? String)?.contains("abandon") == true })
        XCTAssertNil(view.findTappable("abandon"))
        XCTAssertNil(view.findTappable("3. abandon"))
        if !NSWorkspace.shared.isVoiceOverEnabled {
            let identity = try XCTUnwrap(view.read.elements.first { $0.value === chip }?.key)
            _ = try XCTUnwrap(view.accessibilityChildren())
            XCTAssertFalse(view.spokenParts.values.contains { $0.rustItem?.identity == identity && $0.rustInfo?.label.isEmpty == false })
        }
    }
}
