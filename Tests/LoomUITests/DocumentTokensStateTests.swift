import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class DocumentTokensStateTests: XCTestCase {
    private let source = """
    meta tokens = ["listGray": "secondary", "surface": "accent"]
    meta tokensState = "palette"
    state palette = [:]
    state kind = ""
    func tokensFor(k) = k == "call" ? ["surface": "background", "text": "white", "accentSelect": "mix(accent,black,0.15)"] : [:]
    on change(name) {
        if name == "kind" { palette = tokensFor(kind) }
    }
    on paint(hex) { palette = ["card": hex] }
    VStack(spacing: 0) {
        Rect().frame(width: 20, height: 20).fill(.listGray).id("gray")
        Rect().frame(width: 20, height: 20).fill(.surface).id("surface")
        Rect().frame(width: 20, height: 20).fill(.card).id("card")
        Rect().frame(width: 20, height: 20).fill(.accentSelect).id("select")
    }
    """

    private func document(_ text: String, libraries: LoomLibraries? = nil) throws -> Document {
        guard let libraries else { return try Document(data: LoomCompiler.compile(text).encoded()) }
        return try Document(data: LoomCompiler.compile(text, libraries: libraries, trust: .app).encoded())
    }

    func testInitialStateColoursTheFirstFrame() throws {
        let view = openPage(document: try document(source), theme: .dark, initialState: ["palette": .record(["surface": .string("red")])],
                            frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        view.updateNow()
        XCTAssertEqual(try fill(view, "surface"), LoomTheme.dark.colorOrNil(.token("red")))
        XCTAssertEqual(try fill(view, "gray"), LoomTheme.dark.colorOrNil(.token("secondary")))
        XCTAssertEqual(view.theme.colors["surface"], LoomTheme.dark.colors["surface"])
    }

    func testASynchronousSourceSetsTheTokensBeforeTheFirstRender() throws {
        var context = LoomUIContext(theme: .dark, localize: { $0 })
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Test probe.", functions: [
            LoomFunction("kind", kind: .source, access: .app, summary: "Replies at once."),
        ])])
        libraries.implementSource("probe.kind") { _, _, update in
            update(.string("call"))
            return {}
        }
        context.libraries = libraries
        let text = source.replacingOccurrences(of: "state kind = \"\"", with: "import probe\nstate kind = \"\" from probe.kind()")
        let view = openPage(document: try document(text, libraries: libraries), context: context, frame: NSRect(x: 0, y: 0, width: 100, height: 100), trust: .app, startsSources: false, rendersInitially: false)
        view.startSources()
        view.updateNow()
        XCTAssertEqual(try fill(view, "surface"), LoomTheme.dark.colorOrNil(.token("background")))
        XCTAssertEqual(try fill(view, "select"), LoomTheme.dark.colorOrNil(ColorRef(string: "mix(accent,black,0.15)")!))
        XCTAssertEqual(try fill(view, "gray"), LoomTheme.dark.colorOrNil(.token("secondary")))
    }

    func testAStateChangeRecoloursAndFollowsThemeChanges() throws {
        let view = openPage(document: try document(source), theme: .light, frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        view.updateNow()
        XCTAssertEqual(try fill(view, "surface"), LoomTheme.light.colorOrNil(.token("accent")))
        XCTAssertEqual(try fill(view, "card"), LoomTheme.light.colorOrNil(.token("card")))
        view.handle("paint", [.string("#123456")])
        view.updateNow()
        XCTAssertEqual(try fill(view, "card"), LoomTheme.light.colorOrNil(ColorRef(string: "#123456")!))
        XCTAssertEqual(try fill(view, "surface"), LoomTheme.light.colorOrNil(.token("accent")))
        view.replaceTheme(.dark)
        view.updateNow()
        XCTAssertEqual(try fill(view, "card"), LoomTheme.dark.colorOrNil(ColorRef(string: "#123456")!))
        XCTAssertEqual(try fill(view, "surface"), LoomTheme.dark.colorOrNil(.token("accent")))
        XCTAssertEqual(view.theme.colors["card"], LoomTheme.dark.colors["card"])
        view.handle("paint", [.string("nope@")])
        view.updateNow()
        XCTAssertEqual(try fill(view, "card"), LoomTheme.dark.colorOrNil(.token("card")))
    }

    func testLayerHostReadsTheSlot() throws {
        let host = LoomLayerHost(document: try document(source), theme: .dark, initialState: ["palette": .record(["card": .string("#102030")])],
                                 size: CGSize(width: 100, height: 100))
        host.updateNow()
        XCTAssertEqual((host.element(id: "card")?.renderObject as? CALayer)?.backgroundColor, LoomTheme.dark.colorOrNil(ColorRef(string: "#102030")!))
    }
}
