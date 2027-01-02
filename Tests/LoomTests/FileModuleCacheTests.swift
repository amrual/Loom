import Foundation
import XCTest
@testable import LoomCompiler
import LoomCore

final class FileModuleCacheTests: XCTestCase {
    func testFolderBuildWritesTheScreenManifestFromDocumentHeaders() throws {
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent("loom-manifest-\(UUID().uuidString)")
        let source = root.appendingPathComponent("Loom"), output = root.appendingPathComponent("Output")
        try manager.createDirectory(at: source, withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        for (name, text) in ["plain": "Text(\"Plain\")", "shared": "let answer = 42",
                             "gift": "requires account, peerId\nimport giftCards\nimport format\nstate peerId = nil\nText(\"Gift\")"] {
            try text.write(to: source.appendingPathComponent(name + ".loom"), atomically: true, encoding: .utf8)
        }
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries([LoomLibrary(name: "giftCards", summary: "Cards", binding: "Gifts.Cards", functions: [])]))
        let prelude = try LoomCompiler.PreparedPrelude("")
        for compiled in [["gift.loom", "plain.loom", "shared.loom"], []] {
            let result = LoomScreenBuild.buildFolder(source: source, output: output, cache: root.appendingPathComponent("Cache"), identity: "test", prelude: { prelude }, libraries: { libraries }, log: { XCTFail($0) })
            XCTAssertEqual(result.compiled, compiled)
            let screen = source.appendingPathComponent("gift.loom")
            let built = try LoomScreenBuild.compile(file: screen, prelude: prelude, libraries: libraries)
            XCTAssertEqual(built.inputs.map(\.path), [screen.resolvingSymlinksInPath().path])
            XCTAssertEqual(built.binary, try Data(contentsOf: output.appendingPathComponent("gift.loomb")))
            let headers = try LoomScreenHeader.headers(manifest: Data(contentsOf: output.appendingPathComponent(LoomScreenHeader.manifestName)))
            XCTAssertEqual(headers, [LoomScreenHeader(id: "gift", requires: ["account", "peerId"], libraries: ["giftCards"]), LoomScreenHeader(id: "plain")])
        }
    }

    func testScreenHeaderListsBoundLibrariesImportedByModules() throws {
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries([LoomLibrary(name: "giftCards", summary: "Cards", binding: "Gifts.Cards", functions: [])]))
        let document = try LoomCompiler.compile("""
        import parts from "./parts.loom"
        parts.Gift()
        """, libraries: libraries, modules: { path, _ in
            LoomModuleSource(id: path, text: "import giftCards\ncomponent Gift { Text(\"Gift\") }")
        })
        XCTAssertEqual(LoomScreenHeader(id: "gift", meta: document.meta).libraries, ["giftCards"])
    }

    func testRequirementsNameAnAccountOrStateSlots() throws {
        let document = try LoomCompiler.compile("requires account, peerId\nstate peerId = nil\nText(\"Gift\")")
        let header = LoomScreenHeader(id: "gift", meta: document.meta)
        XCTAssertTrue(header.requiresAccount)
        XCTAssertTrue(header.isSatisfied(hasAccount: true, state: ["peerId": "1"]))
        XCTAssertFalse(header.isSatisfied(hasAccount: false, state: ["peerId": "1"]))
        XCTAssertFalse(header.isSatisfied(hasAccount: true, state: ["peerId": .null]))
        XCTAssertFalse(header.isSatisfied(hasAccount: true, state: [:]))
    }

    func testPreludeCacheRefreshesCanonicallyEquivalentCaptions() throws {
        let cache = LoomCompiler.PreludeCache()
        let first = "Café/Cafe\u{301}"
        let second = "Cafe\u{301}/Café"
        XCTAssertEqual(first, second)
        XCTAssertEqual(first.utf8.count, second.utf8.count)
        for caption in [first, first, second, second, first] {
            let prelude = "component Caption { Text(\"\(caption)\") }"
            let cached = try LoomCompiler.compileWithSourceMap("Caption()", prelude: prelude, preludeCache: cache)
            let fresh = try LoomCompiler.compileWithSourceMap("Caption()", prelude: prelude)
            XCTAssertEqual(cached.document.encoded(), fresh.document.encoded())
            XCTAssertEqual(cached.sourceMap, fresh.sourceMap)
            XCTAssertEqual(try LoomCompiler.compile("func f(n) = n\nCaption()", prelude: prelude, preludeCache: cache, sourceID: "caption", prune: true).encoded(), try LoomCompiler.compileForBuild("func f(n) = n\nCaption()", prelude: .init(prelude), libraries: nil, resources: nil, modules: nil, sourceID: "caption").encoded())
            let runtime = LoomTestPage(document: cached.document)
            XCTAssertEqual(Array(runtime.root.style.text.utf8), Array(caption.utf8))
        }
    }

    func testMetaThatReadsStateIsEvaluatedFromTheOpeningArguments() throws {
        let source = """
            state kind = "greeting"
            func screen(name) = "business." + name
            meta analytics = screen(kind)
            meta button = kind == "away" ? l10n("Away") : nil
            meta width = 340
            on primary() { kind = "done" }
            Text(kind)
            """
        let document = try LoomCompiler.compile(source)
        XCTAssertEqual(document.meta["analytics"], "business.greeting")
        XCTAssertEqual(document.meta["width"], 340)
        for document in [document, try Document(data: document.encoded())] {
            XCTAssertEqual(document.openingMeta(state: [:]), ["analytics": "business.greeting", "button": .null])
            XCTAssertEqual(document.openingMeta(state: ["kind": "away"], environment: DefaultEnvironment(strings: ["Away": "Send"])), ["analytics": "business.away", "button": "Send"])
        }
        XCTAssertEqual(try LoomCompiler.compile("meta width = 340\nText(\"\")").openingMeta(state: [:]), [:])
        XCTAssertThrowsError(try LoomCompiler.compile("meta width = missing\nText(\"\")"))
    }
}
