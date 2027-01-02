import Foundation
import LoomCompiler
import LoomCore
@testable import LoomTools
@testable import LoomUI
import XCTest

final class AgentToolsTests: XCTestCase {
    private let home = "import shop\nstate count = 1\nVStack {\n    PriceTag(label: \"Tea\")\n    Text(l10n(\"Cart.Title\")).id(\"title\").padding(8)\n    Button(\"Buy\") { shop.buy(\"tea\") }\n}\n"

    private func screenPath(_ id: String) -> String { "packages/Shop/Sources/ShopUI/Loom/\(id).loom" }

    private func makeRepository() throws -> URL {
        let repo = try temporaryFolder()
        try write(screenPath("shop.home"), home, in: repo)
        try write(screenPath("shop.empty"), "Text(\"Nothing here\")\n", in: repo)
        try write("en.strings", "\"Cart.Title\" = \"Your cart\";\n\"Cart.Empty\" = \"Nothing here\";\n\"Cart.Total\" = \"Total\";\n", in: repo)
        try write("overrides/shop.empty.loom", "Text(\"Changed\")\n", in: repo)
        return repo
    }

    private var profile: LoomHostProfile {
        let shop = LoomLibrary(name: "shop", summary: "Shop helpers.", functions: [
            LoomFunction("buy", ["id"], kind: .action, access: .user, summary: "Buys an item."),
            LoomFunction("refund", ["id"], kind: .action, access: .app, summary: "Returns an item."),
        ])
        return LoomHostProfile(name: "Shop", prelude: { "let pageInset = 16\ncomponent PriceTag(label) { Text(label) }\n" }, preludeDocs: { "# Shop prelude\n" },
                               docs: ["checkout": { "# Checkout guide\n\nShow the currency.\n" }],
                               libraries: { LoomLibraries.standard.merged(with: LoomLibraries([shop])) },
                               tooling: LoomHostTooling(stringsPath: "en.strings"))
    }

    override func setUpWithError() throws {
        let saved = (LoomHostProfile.current, LoomCompilation.compile, LoomCompilation.compileWithModules)
        addTeardownBlock { (LoomHostProfile.current, LoomCompilation.compile, LoomCompilation.compileWithModules) = saved }
        LoomHostProfile.current = profile
        LoomCompilation.useCompiler { _ in nil }
    }

    @discardableResult
    private func write(_ path: String, _ content: String, in folder: URL) throws -> URL {
        let url = folder.appendingPathComponent(path)
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(content.utf8).write(to: url)
        return url
    }

    private func host(_ repo: URL, overrides: String = "overrides", signer: LoomOverrideSigner? = nil, themes: @escaping () -> [(name: String, theme: LoomTheme)] = { [] }) -> LoomDirectoryHost {
        let folder = repo.appendingPathComponent(screenPath("shop.home")).deletingLastPathComponent()
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        let screens = Dictionary(uniqueKeysWithValues: files.filter { $0.pathExtension == "loom" }.map { ($0.deletingPathExtension().lastPathComponent, $0) })
        let strings = LoomPortableCheck.loadStrings(repo.appendingPathComponent("en.strings"))
        var context = LoomUIContext(theme: .light, localize: { strings[$0] ?? $0 })
        context.libraries = LoomPortableCheck.buildRegistry(profile: profile, libraries: [])
        return LoomDirectoryHost(bundled: { screens }, overrides: repo.appendingPathComponent(overrides), renderDirectory: repo.appendingPathComponent("renders"),
                                 prelude: profile.prelude, context: { context }, themes: themes, strings: { strings }, signer: signer, requireSignatures: signer != nil)
    }

    private func tool(_ name: String, _ json: String? = nil, in repo: URL, ok: Bool = true, overrides: String = "overrides", file: StaticString = #filePath, line: UInt = #line) throws -> [String: Any] {
        let output = LoomAgentTools(host: host(repo, overrides: overrides)).callJSON(name, json ?? "{}")
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(output.utf8)) as? [String: Any], file: file, line: line)
        XCTAssertEqual(object["ok"] as? Bool, ok, output, file: file, line: line)
        return object
    }

    private func failure(_ name: String, _ json: String, in repo: URL, file: StaticString = #filePath, line: UInt = #line) throws -> String {
        try XCTUnwrap(tool(name, json, in: repo, ok: false, file: file, line: line)["error"] as? String, file: file, line: line)
    }

    private func json(_ object: [String: Any]) throws -> String {
        String(decoding: try JSONSerialization.data(withJSONObject: object), as: UTF8.self)
    }

    func testTheSwiftHostAnswersTheTools() throws {
        let repo = try makeRepository()
        let schemas = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(LoomAgentTools.schemas.utf8)) as? [[String: Any]])
        XCTAssertEqual(schemas.count, 33)
        XCTAssertTrue(try XCTUnwrap(schemas[0]["description"] as? String).hasSuffix("Host topics: checkout (Checkout guide)."))
        XCTAssertEqual(try failure("loom_other", "{}", in: repo), "unknown tool loom_other; tools: " + schemas.compactMap { $0["name"] as? String }.joined(separator: ", "))
        XCTAssertEqual(try tool("loom_docs", "{\"topic\": \"prelude\"}", in: repo)["text"] as? String, "# Shop prelude\n")
        XCTAssertEqual(try tool("loom_docs", "{\"topic\": \"checkout\"}", in: repo)["text"] as? String, "# Checkout guide\n\nShow the currency.\n")
        let strings = try XCTUnwrap(tool("loom_strings", "{\"query\": \"cart\"}", in: repo)["strings"] as? [[String: String]])
        XCTAssertEqual(strings.compactMap { $0["key"] }, ["Cart.Empty", "Cart.Title", "Cart.Total"])
        let screens = try XCTUnwrap(tool("loom_list_screens", in: repo)["screens"] as? [[String: String]])
        XCTAssertEqual(screens, [["id": "shop.empty", "origin": "override"], ["id": "shop.home", "origin": "bundled"]])

        let edits = [["old": "\"Tea\"", "new": "\"Cocoa\""]]
        XCTAssertEqual(try tool("loom_edit_screen", json(["id": "shop.home", "edits": edits]), in: repo)["version"] as? Int, 1)
        XCTAssertEqual(try tool("loom_undo", "{\"id\": \"shop.home\"}", in: repo)["version"] as? Int, 0)
        XCTAssertEqual(try tool("loom_read_screen", "{\"id\": \"shop.home\"}", in: repo)["source"] as? String, home)
        let components = "let pageInset = 24\ncomponent Badge(label) { Text(label) }\n"
        XCTAssertEqual(try tool("loom_write_components", json(["source": components]), in: repo)["version"] as? Int, 1)
        XCTAssertEqual(try tool("loom_read_components", in: repo)["source"] as? String, components)
        XCTAssertEqual(try tool("loom_revert_components", in: repo)["version"] as? Int, 0)
    }

    func testTheToolsReadOnlyTheChangesThatTheAppShows() throws {
        let repo = try makeRepository()
        let secret = repo.appendingPathComponent("secret.loom")
        try Data("Text(\"secret\")".utf8).write(to: secret)
        let overrides = repo.appendingPathComponent("overrides")
        for name in ["shop.home", "components"] {
            try FileManager.default.createSymbolicLink(at: overrides.appendingPathComponent("\(name).loom"), withDestinationURL: secret)
        }
        XCTAssertEqual(try tool("loom_read_screen", "{\"id\": \"shop.home\"}", in: repo)["source"] as? String, home)
        let components = try tool("loom_read_components", in: repo)
        XCTAssertEqual(components["source"] as? String, "")
        XCTAssertEqual(components["problem"] as? String, "expected a regular Loom source file of at most 1 MiB")
        XCTAssertEqual(try tool("loom_write_components", json(["source": "let pageInset = 24\n"]), in: repo)["problem"] as? String, components["problem"] as? String)
        XCTAssertNil(try tool("loom_read_components", in: repo)["problem"])
        XCTAssertEqual(try String(contentsOf: secret, encoding: .utf8), "Text(\"secret\")")

        let host = host(repo, signer: LoomOverrideSigner { nil })
        XCTAssertEqual(host.source(of: "shop.empty"), "Text(\"Nothing here\")\n")
        XCTAssertEqual(host.screens().map(\.origin), ["override, not used", "override, not used"])
        let rows = (100 ..< 170).map { "row.\($0)" }
        for row in rows { try Data("Text(1)".utf8).write(to: overrides.appendingPathComponent("\(row).loom")) }
        XCTAssertEqual(host.screens().map(\.id).filter { $0.hasPrefix("row.") }, rows, "more than the 64 that follow an update")
    }

    func testGraphResumesAfterTheLastScannedScreenAndReadsComponentsOncePerRequest() throws {
        let repo = try temporaryFolder()
        for index in (100...134).reversed() {
            let source = index == 101 ? "Badge(label: \"Tea\")" : index % 2 == 0 ? "PriceTag(label: \"Tea\")" : "Text(\"Tea\")"
            try write(screenPath("shop.\(index)"), source, in: repo)
        }
        try write("overrides/components.loom", "component Badge(label) { Text(label) }", in: repo)
        var reads = 0
        let unsigned = host(repo, signer: LoomOverrideSigner {
            reads += 1
            return nil
        })
        XCTAssertEqual(unsigned.components(), "")
        let once = reads
        XCTAssertGreaterThan(once, 0)
        reads = 0
        let tools = LoomAgentTools(host: unsigned)
        let first = tools.call("loom_graph", ["query": "PriceTag"])
        XCTAssertEqual(reads, once)
        XCTAssertEqual(first["unavailable"] as? [String], ["shop.101"])
        XCTAssertEqual(first["scanned"] as? Int, 32)
        let next = try XCTUnwrap(first["next"] as? Int)
        XCTAssertEqual(next, 32)
        let last = tools.call("loom_graph", ["query": "PriceTag", "offset": next])
        XCTAssertEqual(reads, 2 * once)
        XCTAssertEqual(last["scanned"] as? Int, 3)
        XCTAssertNil(last["next"])
        let users = try [first, last].flatMap { try XCTUnwrap($0["users"] as? [[String: Any]]) }
        XCTAssertEqual(users.compactMap { $0["screen"] as? String }, stride(from: 100, through: 134, by: 2).map { "shop.\($0)" })
        let updated = LoomAgentTools(host: host(repo)).call("loom_graph", ["query": "Badge"])
        XCTAssertEqual((updated["users"] as? [[String: Any]])?.compactMap { $0["screen"] as? String }, ["shop.101"])
    }

    func testNumbersFromFoundationAreNotMistakenForBooleans() throws {
        let repo = try makeRepository()
        let tools = LoomAgentTools(host: host(repo))
        for value in [NSNumber(value: 0), NSNumber(value: 1), NSNumber(value: 1.0)] as [Any] + [0, 1, 1.0] {
            XCTAssertEqual(tools.call("loom_graph", ["query": "PriceTag", "offset": value])["ok"] as? Bool, true, "\(value)")
        }
        for value in [NSNumber(value: true), NSNumber(value: false)] as [Any] + [true, false] {
            XCTAssertEqual(tools.call("loom_graph", ["query": "PriceTag", "offset": value])["error"] as? String, "offset must be a whole number", "\(value)")
        }
    }

    func testErrorsAndTitlesReadWindowsLineEnds() throws {
        let repo = try makeRepository()
        let tools = LoomAgentTools(host: host(repo))
        let source = "state count = 1\r\nshop.buy(\"tea\")\r\nText(\"a\")\r\n"
        let errors = tools.compileErrors(LoomCompilation.Failure(message: "bad", line: 2, column: 1), source: source)["errors"] as? [[String: Any]]
        XCTAssertEqual((errors?.first?["text"] as? String).map { Array($0.utf8) }, Array("shop.buy(\"tea\")".utf8))
        XCTAssertEqual(LoomAgentTools.firstLine(mentioning: "shop.buy is not allowed", in: source), 2)

        let saved = LoomHostProfile.current
        LoomHostProfile.current = LoomHostProfile(name: "Shop", prelude: { "" }, docs: ["checkout": { "# Checkout guide\r\n\r\nShow the currency.\r\n" }], libraries: { .standard })
        defer { LoomHostProfile.current = saved }
        XCTAssertTrue(LoomAgentTools.schemas.contains(" Host topics: checkout (Checkout guide).\""))
    }

    func testAModuleErrorQuotesOneLineOfAWindowsSource() throws {
        let folder = try temporaryFolder()
        let screen = try write("news.loom", "import \"./row.loom\"\nVStack { Row() }\n", in: folder)
        try write("row.loom", "component Row() { Text(\"a\") }\n", in: folder)
        let savedCompile = LoomCompilation.compile, savedCompileWithModules = LoomCompilation.compileWithModules
        LoomCompilation.useCompiler { _ in nil }
        defer { (LoomCompilation.compile, LoomCompilation.compileWithModules) = (savedCompile, savedCompileWithModules) }
        let saved = LoomScreenResolver.sources
        let catalog = LoomSourceCatalog()
        catalog.update(screens: ["news": screen])
        LoomScreenResolver.sources = catalog
        defer { LoomScreenResolver.sources = saved }
        let result = host(folder).checkModule(id: "row", source: "component Line() {\r\n    Text(\"a\")\r\n}\r\n")
        let error = try XCTUnwrap((result["errors"] as? [[String: Any]])?.first)
        XCTAssertEqual(error["line"] as? Int, 2, "\(error)")
        XCTAssertEqual((error["text"] as? String).map { Array($0.utf8) }, Array("    Text(\"a\")".utf8), "\(error)")
    }

    func testScreenIdsCannotLeaveTheFolders() throws {
        let repo = try makeRepository()
        try write("secret.loom", "Text(\"secret\")\n", in: repo)
        try write("overrides/components.loom", "component Extra() { Text(\"extra\") }\n", in: repo)
        for id in ["../secret", "../../secret", "..", "/secret", "a/../../secret", "..\\secret", "components", repo.appendingPathComponent("secret").path] {
            XCTAssertEqual(try failure("loom_read_screen", try json(["id": id]), in: repo), "unknown screen \(id); see loom_list_screens")
            XCTAssertEqual(try failure("loom_check", try json(["id": id, "source": "Text(\"a\")"]), in: repo), "no screen \(id)")
        }
        let broken = try tool("loom_check", try json(["id": "../secret", "source": "Text("]), in: repo)
        XCTAssertNotNil(broken["errors"])
        XCTAssertNil(broken["diff"])
    }

    func testModulesCannotLeaveTheFolder() throws {
        let repo = try makeRepository()
        try write("packages/Shop/Sources/ShopUI/secret.loom", "component Secret() { Text(\"secret\") }\n", in: repo)
        try write(screenPath("shop.parts"), "component Part() { Text(\"part\") }\n", in: repo)
        func check(_ path: String) throws -> [String: Any] {
            let name = path.contains("secret") ? "Secret" : "Part"
            return try tool("loom_check", try json(["id": "shop.home", "source": "import \"\(path)\"\nstate count = 1\n\(name)()\n"]), in: repo)
        }
        XCTAssertNil(try check("./shop.parts.loom")["errors"])
        let escaped = try XCTUnwrap((check("../secret.loom")["errors"] as? [[String: Any]])?.first?["message"] as? String)
        XCTAssertTrue(escaped.contains("module path leaves the source directory"), escaped)
    }

    func testLinksAndSizesKeepTheLimitsOfTheScreenFolder() throws {
        let repo = try makeRepository()
        let outside = try write("outside/secret.loom", "Text(\"secret\")\n", in: temporaryFolder())
        let module = try write("outside/parts.loom", "component Part() { Text(\"secret\") }\n", in: temporaryFolder())
        let folder = repo.appendingPathComponent("packages/Shop/Sources/ShopUI/Loom")
        try FileManager.default.createSymbolicLink(at: folder.appendingPathComponent("shop.link.loom"), withDestinationURL: outside)
        try FileManager.default.createSymbolicLink(at: folder.appendingPathComponent("shop.parts.loom"), withDestinationURL: module)
        XCTAssertEqual(try failure("loom_read_screen", "{\"id\": \"shop.link\"}", in: repo), "no screen shop.link")
        let source = "import \"./shop.parts.loom\"\nstate count = 1\nPart()\n"
        let imported = try tool("loom_check", try json(["id": "shop.home", "source": source]), in: repo)
        XCTAssertNotNil(imported["errors"])

        try write(screenPath("shop.large"), "Text(\"" + String(repeating: "a", count: 1 << 20) + "\")\n", in: repo)
        XCTAssertEqual(try failure("loom_read_screen", "{\"id\": \"shop.large\"}", in: repo), "no screen shop.large")
    }

    func testToolsKeepTheCompilerOfTheProcess() throws {
        let previous = (LoomCompilation.compile, LoomCompilation.compileWithModules)
        defer { (LoomCompilation.compile, LoomCompilation.compileWithModules) = previous }
        LoomCompilation.compile = { source, prelude, libraries, trust in
            guard !source.isEmpty else { throw LoomCompilation.Failure(message: "previous compiler") }
            return try previous.0(source, prelude, libraries, trust)
        }
        LoomCompilation.compileWithModules = nil
        XCTAssertNotNil(try tool("loom_check", "{\"source\": \"Text(\\\"a\\\")\"}", in: makeRepository())["nodes"])
        XCTAssertNil(LoomCompilation.compileWithModules)
        XCTAssertThrowsError(try LoomCompilation.compile("", nil, nil, .app)) { XCTAssertEqual("\($0)", "previous compiler") }
    }

    func testEditingToolsRejectInvalidIdsAndCreateFreshOverridesFolder() throws {
        let repo = try makeRepository()
        try write("secret.loom", "Text(\"secret\")\n", in: repo)
        for id in ["../secret", "..\\secret", "shop.gone", "components"] {
            XCTAssertEqual(try failure("loom_write_screen", try json(["id": id, "source": "Text(\"a\")"]), in: repo), "unknown screen \(id); see loom_list_screens")
            XCTAssertEqual(try failure("loom_edit_screen", try json(["id": id, "edits": [["old": "a", "new": "b"]]]), in: repo), "unknown screen \(id); see loom_list_screens")
            XCTAssertEqual(try failure("loom_revert_screen", try json(["id": id]), in: repo), "unknown screen \(id); see loom_list_screens")
        }
        for id in ["../secret", "..\\secret", "shop.gone"] {
            XCTAssertEqual(try failure("loom_history", try json(["id": id]), in: repo), "unknown screen \(id); see loom_list_screens")
            XCTAssertEqual(try failure("loom_undo", try json(["id": id]), in: repo), "unknown screen \(id); see loom_list_screens")
            XCTAssertEqual(try failure("loom_redo", try json(["id": id]), in: repo), "unknown screen \(id); see loom_list_screens")
            XCTAssertEqual(try failure("loom_goto", try json(["id": id, "version": 0]), in: repo), "unknown screen \(id); see loom_list_screens")
        }

        let coffee = home.replacingOccurrences(of: "\"Tea\"", with: "\"Coffee\"")
        _ = try tool("loom_write_screen", json(["id": "shop.home", "source": coffee]), in: repo, overrides: "fresh_overrides")
        XCTAssertEqual(try String(contentsOf: repo.appendingPathComponent("fresh_overrides/shop.home.loom"), encoding: .utf8), coffee)
    }

    private func refuses(_ tools: LoomAgentTools, _ name: String, _ args: [String: Any], _ text: String, line: UInt = #line) {
        XCTAssertEqual(tools.call(name, args)["error"] as? String, text, name, line: line)
    }

    func testARefusedChangeKeepsItsTextAndItsPlace() throws {
        let repo = try makeRepository()
        try write(screenPath("shop.lock"), home, in: repo)
        try write(screenPath("shop.pay"), "meta sensitive = true\nText(\"secret\")\n", in: repo)
        let locked = LoomScreenResolver.lockedScreen
        defer { LoomScreenResolver.lockedScreen = locked }
        LoomScreenResolver.lockedScreen = { $0 == "shop.lock" }
        let host = host(repo), tools = LoomAgentTools(host: host)
        let broken = [["old": "Text", "new": "Text(("]]
        for (id, text) in [("shop.lock", "shop.lock is a locked screen and can't be changed"), ("shop.pay", "shop.pay is a sensitive screen and can't be changed")] {
            refuses(tools, "loom_write_screen", ["id": id, "source": "Text("], text)
            refuses(tools, "loom_edit_screen", ["id": id, "edits": broken], text)
            refuses(tools, "loom_check", ["id": id, "source": "Text("], text)
            refuses(tools, "loom_history", ["id": id], text)
            refuses(tools, "loom_undo", ["id": id, "steps": -1], text)
            refuses(tools, "loom_redo", ["id": id, "property": "padding"], text)
            refuses(tools, "loom_goto", ["id": id], text)
            refuses(tools, "loom_task", ["screen": id, "goal": "x"], text)
        }
        refuses(tools, "loom_write_screen", ["source": "Text("], "missing id")
        refuses(tools, "loom_write_screen", ["id": "shop.home"], "missing source")
        refuses(tools, "loom_edit_screen", ["id": "shop.home"], "edits is a list of {\"old\": text, \"new\": text}")
        refuses(tools, "loom_undo", ["id": "shop.home"], "shop.home is already the original version; nothing to undo")
        refuses(tools, "loom_undo", ["id": "shop.home", "steps": -1], "steps must be a whole number")
        refuses(tools, "loom_redo", ["id": "shop.home"], "shop.home is already the newest version; nothing to redo")
        refuses(tools, "loom_goto", ["id": "shop.home"], "missing version; see loom_history")
        refuses(tools, "loom_goto", ["id": "shop.home", "version": 7], "shop.home has no version 7; versions: 0")
        refuses(tools, "loom_goto", ["id": "shop.home", "property": "padding"], "Specify an element to restore")
        refuses(tools, "loom_goto", ["id": "shop.home", "element": "title"], "Missing version")
        refuses(tools, "loom_goto", ["id": "shop.home", "element": "title", "version": 7], "No such version")
        refuses(tools, "loom_diff", ["id": "shop.home"], "Missing version")
        refuses(tools, "loom_undo", ["id": "components"], "components is already the original version; nothing to undo")
        refuses(tools, "loom_write_components", [:], "missing source")
        refuses(tools, "loom_write_components", ["source": "component A( {"], "components do not compile: 1:14: expected identifier")
        refuses(tools, "loom_pending_changes", ["failed": "shop.home"], "shop.home has no change waiting to be redone")
        refuses(tools, "loom_pending_changes", ["retry": "shop.home"], "shop.home has no failed change to retry")
        refuses(tools, "loom_ast", ["id": "shop.home", "edits": [["old": "a"]]], "Expected structural operations")
        for (version, label) in ["Milk", "Cocoa"].enumerated() {
            let written = tools.call("loom_write_screen", ["id": "shop.home", "source": home.replacingOccurrences(of: "Tea", with: label)])
            XCTAssertEqual(written["version"] as? Int, version + 1, "\(written)")
        }
        host.drafts = (read: { $0 == "shop.home" ? "Text(\"draft\")" : nil }, write: { _, _ in false })
        refuses(tools, "loom_goto", ["id": "shop.home", "element": "title", "version": 1], "Save the screen first")
        refuses(tools, "loom_task", ["screen": "shop.home", "goal": "x"], "Save any draft first and select a screen with source")
        host.drafts = nil
        try write(screenPath("shop.home"), home.replacingOccurrences(of: "state count = 1", with: "state count = 1\nstate total = 0"), in: repo)
        refuses(tools, "loom_undo", ["id": "shop.home"], "version 1 of shop.home no longer fits the screen: missing state: total")
        let compile = LoomCompilation.compile
        var compiled = 0
        LoomCompilation.compile = {
            compiled += 1
            try self.write("overrides/shop.empty.loom", "Text(\"meanwhile \(compiled)\")", in: repo)
            return try compile($0, $1, $2, $3)
        }
        refuses(tools, "loom_write_screen", ["id": "shop.empty", "source": "Text(\"mine\")"], "Screen changed during validation")
        XCTAssertEqual(host.source(of: "shop.empty"), "Text(\"meanwhile \(compiled)\")")
    }

    func testTheReadingToolsSayWhatIsMissing() throws {
        let repo = try makeRepository()
        let gone = try write(screenPath("shop.gone"), "Text(\"Here\")\n", in: repo)
        try write(screenPath("shop.torn"), "Text(", in: repo)
        let tools = LoomAgentTools(host: host(repo, themes: { [("Day", .light), ("Night", .dark)] }))
        XCTAssertEqual(tools.call("loom_write_screen", ["id": "shop.gone", "source": "Text(\"Changed\")"])["version"] as? Int, 1)
        try FileManager.default.removeItem(at: gone)
        try FileManager.default.removeItem(at: repo.appendingPathComponent("overrides/shop.gone.loom"))
        refuses(tools, "loom_read_screen", ["id": "shop.gone"], "no screen shop.gone")
        refuses(tools, "loom_edit_screen", ["id": "shop.gone", "edits": [["old": "a", "new": "b"]]], "no screen shop.gone")
        refuses(tools, "loom_graph", ["query": "shop.gone"], "Missing shop.gone")
        refuses(tools, "loom_budget", ["screen": "shop.gone"], "Screen unavailable")
        refuses(tools, "loom_diff", ["id": "shop.gone", "version": 1], "No current source")
        refuses(tools, "loom_diff", ["id": "shop.torn", "version": 0], "Cannot preview shop.torn")
        refuses(tools, "loom_diff", ["id": "shop.home", "version": 0, "points": -1], "points must be a non-negative number")
        refuses(tools, "loom_render", [:], "pass source or id")
        refuses(tools, "loom_render", ["id": "shop.home", "theme": "Dusk"], "unknown theme Dusk; themes: Day, Night")
        refuses(tools, "loom_tree", ["screen": "shop.home", "element": "nowhere"], "No element nowhere within the budget")
        refuses(tools, "loom_demo", [:], "pass source or id")
        refuses(tools, "loom_docs", ["topic": "qqqq"], "nothing named qqqq in the docs; \"search qqqq\" finds lines that mention it. Topics: \(LoomDocs.topics.joined(separator: ", ")); also a view, modifier or function name, \"<topic> <heading>\" or \"search <words>\"")
    }

    func testATaskLeavesAScreenThatChangedMeanwhile() throws {
        let repo = try makeRepository()
        let file = try write(screenPath("shop.tight"), #"VStack(spacing: 3) { Text("Skin name").frame(width: 12).lineLimit(1).id("title") }"#, in: repo)
        var changes = false
        let tools = LoomAgentTools(host: host(repo, themes: {
            if changes { try? Data("Text(\"meanwhile\")".utf8).write(to: file) }
            return []
        }))
        var task: [String: Any] = ["screen": "shop.tight", "goal": "fix spacing", "budget": 3, "dry_run": true]
        XCTAssertEqual(tools.call("loom_task", task)["stop"] as? String, "success")
        task["dry_run"] = nil
        changes = true
        refuses(tools, "loom_task", task, "Screen changed during task")
        XCTAssertEqual(tools.host.source(of: "shop.tight"), "Text(\"meanwhile\")")
        XCTAssertEqual(try tools.host.history(id: "shop.tight").current, 0)
    }

    func testAnOpenEditorKeepsTheChangeUntilItIsApplied() throws {
        let repo = try makeRepository()
        let host = host(repo), file = repo.appendingPathComponent("overrides/shop.home.loom")
        var drafts: [String: String] = [:]
        host.drafts = (read: { drafts[$0] }, write: { drafts[$0] = $1; return true })
        let tools = LoomAgentTools(host: host)
        let edited = home.replacingOccurrences(of: "\"Tea\"", with: "\"Latte\"")
        let drafted = tools.call("loom_write_screen", ["id": "shop.home", "source": edited])
        XCTAssertEqual(drafted["ok"] as? Bool, true, "\(drafted)")
        XCTAssertEqual(drafted["draft"] as? Bool, true, "\(drafted)")
        XCTAssertEqual(drafted["installed"] as? Bool, false, "\(drafted)")
        XCTAssertEqual(drafts["shop.home"], edited)
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.path))

        let applied = tools.call("loom_write_screen", ["id": "shop.home", "source": edited, "apply": true])
        XCTAssertEqual(applied["ok"] as? Bool, true, "\(applied)")
        XCTAssertEqual(applied["version"] as? Int, 1, "\(applied)")
        XCTAssertEqual(try String(contentsOf: file, encoding: .utf8), edited)
    }
}
