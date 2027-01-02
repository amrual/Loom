@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

extension Screen {
    var privateBlocks: [UInt32] { (0...).lazy.map { loom_text_private_block(self.type.privatePage, $0) }.prefix { $0 != 0 }.map { $0 } }
    func rolling(_ e: Element, at time: Double) -> Bool {
        guard let id = hostedPage?.handles([e]).first?.id else { return false }
        return loom_text_private_rolling(type.privatePage, UInt64(truncatingIfNeeded: id), time)
    }
}

final class SecretTextTests: DesktopTextTestCase {
    private var retained = Set<String>()
    override var size: CGSize { CGSize(width: 400, height: 200) }

    private func open(_ source: String = """
    VStack(alignment: .leading) {
        Text("ignored").secretText("phrase.0").id("word")
        Text("plain").id("plain")
    }
    """) throws -> Screen {
        let screen = try super.open(source)
        #if LOOM_CAPTURE
        screen.type.shaper.onRetainedParagraph = { [weak self] in self?.retained.insert($0) }
        #endif
        return screen
    }

    private func hostValue(_ screen: Screen, _ id: String) throws -> String {
        let e = try element(screen, id)
        return e.style.secretText.isEmpty ? screen.type.content(e).spans.map(\.text).joined() : screen.type.secret(e.style)
    }

    private func holds(_ screen: Screen, _ text: String) -> Bool {
        let type = screen.type
        return (Array(type.blocks.keys) + type.layouts.keys).contains { $0.spans.contains { $0.text == text } }
            || retained.contains(text)
    }

    private func set(_ screen: Screen, _ text: String?, at time: Double = 0) {
        screen.setSecretText(text, for: "phrase.0")
        screen.frame(size, scale: 1, time: time)
    }

    private func drawnTexts(_ screen: Screen, at time: Double) -> [UInt32] {
        screen.frame(size, scale: 1, time: time)
        return screen.privateBlocks
    }

    private func isKept(_ id: UInt32) -> Bool { loom_text_ascent(id) > 0 }

    private func rolling(_ source: String) throws -> (screen: Screen, texts: [UInt32]) {
        let screen = try open(source)
        set(screen, "1234")
        set(screen, "1734", at: 1)
        return (screen, drawnTexts(screen, at: 1.1))
    }

    func testTheHostTextReplacesTheTextOfTheDocument() throws {
        let screen = try open()
        XCTAssertEqual(try hostValue(screen, "word"), "")
        let empty = try element(screen, "word").frame.width
        set(screen, "abandon")
        XCTAssertEqual(try hostValue(screen, "word"), "abandon")
        XCTAssertGreaterThan(try element(screen, "word").frame.width, empty)
        set(screen, "ability")
        XCTAssertEqual(try hostValue(screen, "word"), "ability")
        set(screen, nil)
        XCTAssertEqual(try hostValue(screen, "word"), "")
        XCTAssertEqual(try element(screen, "word").frame.width, empty)
        XCTAssertEqual(try hostValue(screen, "plain"), "plain")
    }

    func testAFormatDrawsTextOfTheDocumentAroundTheSecret() throws {
        let screen = try open("""
        state position = 2
        VStack { Text("").secretText("phrase.0", format: str(position) + ". %@ %@").id("word") }
        """)
        XCTAssertEqual(try hostValue(screen, "word"), "")
        set(screen, "abandon")
        XCTAssertEqual(try hostValue(screen, "word"), "2. abandon %@")
    }

    func testThePageMeasuresTheFormattedLabelAtItsOwnBaseline() throws {
        let screen = try open("""
        HStack(alignment: .firstBaseline) {
            Text("").secretText("phrase.0", format: "[%@] %@").id("word")
            Text("[طلب 🙂] %@").id("plain")
        }
        """)
        set(screen, "طلب 🙂")
        let word = try element(screen, "word"), plain = try element(screen, "plain")
        XCTAssertEqual(word.frame.size, plain.frame.size)
        XCTAssertEqual(word.frame.minY, plain.frame.minY)
        XCTAssertFalse(screen.privateBlocks.isEmpty)
        XCTAssertNil(word.textLayout)
    }

    func testAnEmptyOrMissingValueClearsOnlyItsLabel() throws {
        let screen = try open("""
        state slot = "phrase.0"
        VStack { Text("").secretText(slot) Text("").secretText("other") }
        """)
        screen.setSecretText("other", for: "other")
        set(screen, "123")
        XCTAssertEqual(screen.privateBlocks.count, 2)
        set(screen, "")
        XCTAssertEqual(screen.privateBlocks.count, 1)
        set(screen, "456")
        XCTAssertEqual(screen.privateBlocks.count, 2)
        screen.show(["slot": .string("absent")])
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(screen.privateBlocks.count, 1)
        screen.show(["slot": .string("phrase.0")])
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(screen.privateBlocks.count, 2)
        set(screen, nil, at: 3)
        XCTAssertEqual(screen.privateBlocks.count, 1)
    }

    func testTheTextStaysOutOfStateAndTheAccessibilityTree() throws {
        let screen = try open()
        set(screen, "abandon")
        XCTAssertFalse("\(screen.accessNodes())".contains("abandon"))
        XCTAssertFalse("\(screen.accessNodes())".contains("ignored"))
        XCTAssertNil(screen.runtime.document.encoded().range(of: Data("abandon".utf8)))
    }

    func testNoCacheKeepsTheText() throws {
        let screen = try open()
        set(screen, "abandon")
        XCTAssertNil(try element(screen, "word").textLayout)
        let block = try XCTUnwrap(screen.privateBlocks.first)
        XCTAssertTrue(isKept(block))
        let plain = try element(screen, "plain")
        XCTAssertFalse(screen.type.isOutdated(plain))
        _ = screen.type.placed(plain)
        XCTAssertFalse(holds(screen, "abandon"))
        XCTAssertTrue(holds(screen, "plain"))
        set(screen, nil)
        XCTAssertFalse(isKept(block))
    }

    func testACounterKeepsItsSecretDigitsOutOfTheCaches() throws {
        let screen = try open(#"VStack { Text("").secretText("phrase.0").counter().id("word") }"#)
        set(screen, "1234")
        set(screen, "1734", at: 1)
        screen.frame(size, scale: 1, time: 1.05)
        XCTAssertFalse(holds(screen, "7"))
        XCTAssertFalse(holds(screen, "1734"))
    }

    func testTheRollingDigitsOfACounterStayUntilTheFrameIsDrawn() throws {
        for modifiers in ["", ".shadow(radius: 4)", ".opacity(0.5).background(\"#111111\")"] {
            let (screen, texts) = try rolling("VStack { Text(\"\").secretText(\"phrase.0\").counter()\(modifiers).id(\"word\") }")
            XCTAssertGreaterThan(texts.count, 5, modifiers)
            XCTAssertEqual(texts.filter(isKept).count, texts.count, modifiers)
            screen.frame(size, scale: 1, time: 2)
            XCTAssertEqual(Set(texts.filter(isKept)), Set(drawnTexts(screen, at: 2.1)), modifiers)
        }
    }

    func testACounterDrawnSeveralTimesInAFrameKeepsRolling() throws {
        for effect in [".mask(\"shimmer\")", ".replicate(count: 2, y: 20)"] {
            let (screen, texts) = try rolling("VStack { VStack { Text(\"\").secretText(\"phrase.0\").counter().id(\"word\") }\(effect) }")
            XCTAssertGreaterThan(texts.count, 10, effect)
            XCTAssertEqual(texts.filter(isKept).count, texts.count, effect)
            XCTAssertEqual(try screen.rolling(element(screen, "word"), at: 1.1), true, effect)
        }
    }

    func testACounterLetsGoOfDigitsThatHaveLeftWhileItRollsOn() throws {
        let (screen, texts) = try rolling(#"VStack { Text("").secretText("phrase.0").counter().id("word") }"#)
        set(screen, "1934", at: 1.3)
        screen.frame(size, scale: 1, time: 1.5)
        let shown = drawnTexts(screen, at: 1.6)
        XCTAssertEqual(shown.count, 5)
        XCTAssertEqual(shown.filter(isKept).count, shown.count)
        XCTAssertTrue(Set(texts.filter(isKept)).isSubset(of: shown))
    }

    func testACounterShowsItsDigitsWhileTheyRoll() throws {
        func shot(_ next: String) throws -> Data {
            let screen = try Screen(document: LoomCompiler.compile("""
            VStack(alignment: .leading) {
                Rect().fill("#00ff00").frame(width: 30, height: 20).onTap { emit("next") }
                Text("").secretText("phrase.0").font(size: 24).counter()
            }.padding(10).fillWidth().fillHeight(alignment: .topLeading)
            """), title: "", size: CGSize(width: 200, height: 80), state: [:])
            screen.setSecretText("1234", for: "phrase.0")
            screen.hear { [unowned screen] _, _ in screen.setSecretText(next, for: "phrase.0") }
            return try pictureData(screen, ["--click", "20,20", "--wait", "0.05"])
        }
        XCTAssertNotEqual(try shot("9876"), try shot(" "))
    }
}
