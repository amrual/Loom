import AppKit
@testable import LoomCore
import LoomCompiler
@testable import LoomTools
import LoomUI
import XCTest

final class DeveloperCommandDiagnosticsTests: XCTestCase {
    private func write(_ name: String, _ source: String, to folder: URL) throws {
        try source.write(to: folder.appendingPathComponent(name), atomically: true, encoding: .utf8)
    }

    private func brokenScreen() throws -> URL {
        let folder = try temporaryFolder()
        try write("a.screen.loom", "state status = 1\n\nVStack {\n    Progress(Double(status) / 3.0)\n}\n", to: folder)
        try write("a.screen.mock.json", "{\"scenarios\": {\"dark\": {\"theme\": \"dark\"}}}\n", to: folder)
        try write("a.screen.test.loom", "test \"t\" { expect(true) }\n", to: folder)
        return folder
    }

    func testNonNumericOptionValuesAreRejected() throws {
        let folder = try temporaryFolder()
        try write("a.loom", "Text(\"Ready\")", to: folder)
        let cli = LoomDeveloperCommand(currentDirectory: folder)
        for args in [["validate", "a.loom", "--width", "wide"], ["validate", "a.loom", "--inset", "8pt"],
                     ["query", "a.loom", "kind=text", "--tokens", "many"], ["tree", "a.loom", "--tokens", "1.5"],
                     ["record", "a.loom", "--step", "last"]] {
            let result = cli.run(args)
            XCTAssertFalse(result.ok, args.joined(separator: " "))
            XCTAssertTrue(result.message.contains("takes"), result.message)
        }
    }

    func testCheckRejectsRepositoryWithoutScreens() throws {
        let folder = try temporaryFolder()
        let cli = LoomDeveloperCommand(currentDirectory: folder)
        let args = ["check", "--repo", "."]
        let empty = cli.run(args)
        XCTAssertFalse(empty.ok)
        XCTAssertTrue(empty.message.contains("no Loom screens"))
        let screens = folder.appendingPathComponent("packages/App/Sources/App/Loom")
        try FileManager.default.createDirectory(at: screens, withIntermediateDirectories: true)
        try write("home.loom", "Text(\"Ready\")", to: screens)
        let populated = cli.run(args)
        XCTAssertTrue(populated.ok, populated.message)
        XCTAssertEqual(populated.payload["checked"] as? Int, 1)
    }

    func testAScreenErrorIsReportedOnceUnderTheScreen() throws {
        let folder = try brokenScreen()
        let result = LoomDeveloperCommand(currentDirectory: folder).run(["check", "a.screen.loom"])
        XCTAssertFalse(result.ok)
        let lines = result.message.components(separatedBy: "\n")
        XCTAssertEqual(lines.first, "Checked 1/3 files (1 screens, 2 sidecars), 1 errors, 0 warnings, 1 skipped")
        XCTAssertEqual(lines.filter { $0.contains("unknown function Double") }.count, 1)
        XCTAssertTrue(lines.contains { $0.contains("a.screen.loom:4:14 unknown function Double. Numbers need no casts") })
        XCTAssertTrue(lines.contains { $0.hasSuffix("a.screen.mock.json skipped: a.screen.loom does not compile") })
    }

    func testAMockCheckedAloneNamesTheScreen() throws {
        let folder = try brokenScreen()
        let result = LoomDeveloperCommand(currentDirectory: folder).run(["check", "a.screen.mock.json"])
        XCTAssertFalse(result.ok)
        XCTAssertTrue(result.message.contains("a.screen.loom:4:14 unknown function Double"))
        XCTAssertFalse(result.message.contains("a.screen.mock.json:"))
    }

    func testCheckReportsUnknownCommandsAndMisplacedFixtureSelection() throws {
        let folder = try temporaryFolder()
        try write("screen.loom", "import format\nText(format.number(1234567)).id(\"n\")\nText(format.time(0)).id(\"t\")", to: folder)
        try write("screen.test.loom", """
        test "typo" {
            exepct(true)
        }
        test "late selection" {
            expect(true)
            fixture("default")
        }
        """, to: folder)

        let cli = LoomDeveloperCommand(currentDirectory: folder)
        let report = cli.run(["check", "screen.loom"])
        XCTAssertFalse(report.ok)
        XCTAssertEqual(report.payload["checked"] as? Int, 1)
        let issues = try XCTUnwrap(report.payload["issues"] as? [[String: Any]])
        XCTAssertEqual(issues.compactMap { $0["line"] as? Int }, [2, 6])
        XCTAssertTrue(issues.allSatisfy { ($0["file"] as? String)?.hasSuffix("/screen.test.loom") == true })
        XCTAssertTrue((issues.first?["message"] as? String)?.hasPrefix("unknown test command exepct") == true)
        XCTAssertEqual(issues.last?["message"] as? String, "fixture must be the first step of a test")

        try write("screen.test.loom", """
        test "alias" { fixture("default"); expect(element("n").text == "1,234,567"); expect(element("t").text.contains("M")) }
        test "canonical" { scenario("default"); expect(true) }
        """, to: folder)
        XCTAssertTrue(cli.run(["check", "screen.loom"]).ok)
        XCTAssertTrue(cli.run(["test", "screen.loom"]).ok)
    }

    func testCheckReportsOnlyLiteralLocalizationReferencesInSourceOrder() throws {
        let folder = try temporaryFolder()
        try write("values.plist", "<plist version=\"1.0\"><dict><key>Known</key><string>Known value</string></dict></plist>", to: folder)
        try write("localized.loom", #"""
        state suffix = "Value"
        VStack {
            Text(l10n("Known"))
            Text(tr("Missing.First"))
            Text(l10n("Dynamic.\(suffix)"))
            Text(l10n("Missing.Second", suffix))
        }
        """#, to: folder)
        let profile = LoomHostProfile.current
        var tooling = profile.tooling
        tooling.stringsPath = "values.plist"
        LoomHostProfile.current = profile.with(tooling: tooling)
        defer { LoomHostProfile.current = profile }

        let command = LoomDeveloperCommand(currentDirectory: folder)
        let result = command.run(["check", "localized.loom", "--repo", "."])
        XCTAssertFalse(result.ok)
        let localizationIssues = (result.payload["issues"] as? [[String: Any]] ?? []).filter {
            ($0["message"] as? String)?.hasPrefix("unknown localization key") == true
        }
        XCTAssertEqual(localizationIssues.compactMap { $0["line"] as? Int }, [4, 6])
        XCTAssertEqual(localizationIssues.compactMap { $0["message"] as? String }, [
            "unknown localization key Missing.First", "unknown localization key Missing.Second"
        ])
    }

    func testATestRunNamesTheScreenThatDoesNotCompile() throws {
        let folder = try brokenScreen()
        let report = try LoomDeveloperTools().test(folder.appendingPathComponent("a.screen.loom"))
        XCTAssertEqual(report.tests.count, 1)
        let result = try XCTUnwrap(report.tests.first)
        XCTAssertTrue(result.file.hasSuffix("a.screen.loom"))
        XCTAssertEqual(result.line, 4)
        XCTAssertEqual(result.name, "a.screen.test.loom did not run, the screen does not compile")
        XCTAssertEqual(result.error?.hasPrefix("unknown function Double. Numbers need no casts"), true)
    }

    func testGraphRejectsMalformedPaginationInsteadOfUsingDefaults() throws {
        let cli = LoomDeveloperCommand(currentDirectory: try temporaryFolder())
        let args = ["graph", "component", "--repo", "."]
        XCTAssertTrue(cli.run(args).ok)
        XCTAssertTrue(cli.run(args + ["--offset", "0", "--limit", "1"]).ok)
        for option in ["--limit", "--offset"] {
            for value in ["1.5", String(Int.max) + "0"] {
                let result = cli.run(args + [option, value])
                XCTAssertFalse(result.ok)
                XCTAssertEqual(result.payload["error"] as? String, "\(option) takes an integer")
            }
        }
    }

    func testDeveloperCommandsAcceptSeveralExplicitLibraryManifests() throws {
        let folder = try temporaryFolder()
        try write("host.json", """
        {"name": "host", "summary": "Host actions", "functions": [
          {"name": "host.send", "parameters": [], "optional": 0, "kind": "action", "access": "public", "summary": "Send"}
        ]}
        """, to: folder)
        try write("stats.json", """
        {"name": "stats", "summary": "Test metrics", "functions": [
          {"name": "stats.record", "parameters": [], "optional": 0, "kind": "action", "access": "public", "summary": "Record"}
        ]}
        """, to: folder)
        try write("screen.loom", """
        import host
        import stats
        Button("Send") { host.send(); stats.record() }.id("send")
        """, to: folder)
        try write("screen.test.loom", """
        test "sends and records" { tap("send"); expectCall("host.send"); expectCall("stats.record") }
        """, to: folder)

        let command = LoomDeveloperCommand(currentDirectory: folder)
        let options = ["--library", "host.json", "--library", "stats.json", "--trust", "untrusted"]
        let checked = command.run(["check", "screen.loom"] + options)
        XCTAssertTrue(checked.ok, checked.message)
        let tested = command.run(["test", "screen.loom"] + options)
        XCTAssertTrue(tested.ok, tested.message)
        XCTAssertEqual(tested.payload["passed"] as? Int, 1)

        let missing = command.run(["check", "screen.loom"] + options + ["--library"])
        XCTAssertFalse(missing.ok)
        XCTAssertEqual(missing.message, "--library requires one value")
        let duplicate = command.run(["check", "screen.loom"] + options + ["--trust", "app"])
        XCTAssertFalse(duplicate.ok)
        XCTAssertEqual(duplicate.message, "--trust requires one value")
    }

    func testDocsPreludeWithoutAHostProfileExplainsAndSucceeds() throws {
        let folder = try temporaryFolder()
        let result = LoomDeveloperCommand(currentDirectory: folder).run(["docs", "prelude", "--json"])
        XCTAssertTrue(result.ok)
        XCTAssertEqual(result.payload["text"] as? String, LoomAgentTools.noPreludeText)
        XCTAssertFalse(LoomDeveloperCommand(currentDirectory: folder).run(["docs", "nosuch", "--json"]).ok)
    }

    func testRecordRejectsInvalidAnonymizationBeforeReturningData() throws {
        let folder = try temporaryFolder()
        try write("sample.loom", "Text(\"Sample\")", to: folder)
        let cli = LoomDeveloperCommand(currentDirectory: folder)
        let args = ["record", "sample.loom", "--anonymize"]
        let invalid = cli.run(args + ["ture"])
        XCTAssertFalse(invalid.ok)
        XCTAssertEqual(invalid.payload["error"] as? String, "--anonymize takes true or false")
        XCTAssertNil(invalid.payload["tree"])
        for flag in [true, false] {
            let report = cli.run(args + [String(flag)])
            XCTAssertTrue(report.ok, report.message)
            XCTAssertEqual(report.payload["anonymized"] as? Bool, flag)
        }
    }

    func testRecordReplaysTheScenarioStrings() throws {
        let folder = try temporaryFolder()
        try write("sample.loom", "Text(l10n(\"demo.title\")).id(\"title\")", to: folder)
        try write("sample.mock.json", "{\"strings\": {\"demo.title\": \"Hello there\"}}", to: folder)
        let report = LoomDeveloperCommand(currentDirectory: folder).run(["record", "sample.loom"])
        XCTAssertTrue(report.ok, report.message)
        let tree = try XCTUnwrap(report.payload["tree"] as? [[String: Any]])
        XCTAssertEqual(tree.first { $0["id"] as? String == "title" }?["text"] as? String, "Hello there")
        XCTAssertEqual(report.payload["matched"] as? Bool, true)
    }

    func testShotNamesTheScenarioAndTheTheme() throws {
        let folder = try temporaryFolder()
        try write("s.loom", "VStack { Text(\"x\") }.frame(width: 100, height: 60)\n", to: folder)
        try write("s.mock.json", "{\"width\": 100, \"height\": 60, \"scenarios\": {\"dark\": {\"theme\": \"dark\"}}}\n", to: folder)
        let cli = LoomDeveloperCommand(currentDirectory: folder)
        XCTAssertTrue(cli.run(["shot", "s.loom", "--dark", "a.png"]).message.hasSuffix("(200×120, scenario default, theme dark)"))
        XCTAssertTrue(cli.run(["shot", "s.loom", "--scenario", "dark", "b.png"]).message.hasSuffix("(200×120, scenario dark, theme dark)"))
        XCTAssertTrue(cli.run(["shot", "s.loom", "c.png"]).message.hasSuffix("(200×120, scenario default, theme light)"))
    }

    func testShotRightToLeftMirrorsTheLayout() throws {
        let folder = try temporaryFolder()
        try write("s.loom", "HStack(spacing: 0) {\n Rect().fill(\"#ff0000\").frame(width: 20, height: 60)\n Spacer()\n}.frame(width: 100, height: 60)\n", to: folder)
        try write("s.mock.json", "{\"width\": 100, \"height\": 60}\n", to: folder)
        let cli = LoomDeveloperCommand(currentDirectory: folder)
        XCTAssertTrue(cli.run(["shot", "s.loom", "ltr.png"]).ok)
        XCTAssertTrue(cli.run(["shot", "s.loom", "--rtl", "rtl.png"]).ok)
        func redAt(_ name: String, x: Int) throws -> Bool {
            let image = try XCTUnwrap(NSBitmapImageRep(data: Data(contentsOf: folder.appendingPathComponent(name))))
            let color = try XCTUnwrap(image.colorAt(x: x, y: 60))
            return color.redComponent > 0.9 && color.greenComponent < 0.1 && color.blueComponent < 0.1
        }
        XCTAssertTrue(try redAt("ltr.png", x: 10))
        XCTAssertFalse(try redAt("ltr.png", x: 190))
        XCTAssertTrue(try redAt("rtl.png", x: 190))
        XCTAssertFalse(try redAt("rtl.png", x: 10))
    }

    private func darkPixels(_ png: URL) throws -> Int {
        let image = try XCTUnwrap(NSBitmapImageRep(data: Data(contentsOf: png)))
        var count = 0
        for y in 0..<image.pixelsHigh {
            for x in 0..<image.pixelsWide {
                guard let color = image.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
                if color.redComponent + color.greenComponent + color.blueComponent < 0.9 { count += 1 }
            }
        }
        return count
    }

    func testShotDrawsTheTextOfNativeFields() throws {
        let folder = try temporaryFolder()
        try write("typed.loom", "state t = \"WWWWWWWW\"\nVStack { TextField(\"\", text: $t).frame(width: 180, height: 30) }.padding(10)\n", to: folder)
        try write("typed.mock.json", "{\"width\": 200, \"height\": 50}\n", to: folder)
        try write("blank.loom", "state t = \"\"\nVStack { TextField(\"\", text: $t).frame(width: 180, height: 30) }.padding(10)\n", to: folder)
        try write("blank.mock.json", "{\"width\": 200, \"height\": 50}\n", to: folder)
        let tools = LoomDeveloperTools()
        _ = try tools.shot(folder.appendingPathComponent("typed.loom"), to: folder.appendingPathComponent("typed.png"))
        _ = try tools.shot(folder.appendingPathComponent("blank.loom"), to: folder.appendingPathComponent("blank.png"))
        XCTAssertEqual(try darkPixels(folder.appendingPathComponent("blank.png")), 0)
        XCTAssertGreaterThan(try darkPixels(folder.appendingPathComponent("typed.png")), 100)
    }

    func testSwipeRunsTheRowsRevealAction() throws {
        let folder = try temporaryFolder()
        try write("rows.loom", """
        state items = [["id": 1, "title": "One"], ["id": 2, "title": "Two"], ["id": 3, "title": "Three"]]
        state archived = []
        ScrollView {
            List {
                for item in items key item.id {
                    HStack { Text(item.title).id("title-\\(item.id)"); Spacer() }.padding(12).fillWidth().id("row-\\(item.id)")
                        .reveal(leading: [["id": "archive", "title": "Archive"]], trailing: [["id": "delete", "title": "Delete", "color": .red]]) {
                            if action == "delete" { items = filter(items, i => i.id != item.id) }
                            if action == "archive" { archived.append(item.id) }
                        }
                }
            }
        }.frame(height: 300)
        """, to: folder)
        try write("rows.test.loom", """
        test "delete" { swipe("row-2", "delete"); expect(count(state("items")) == 2 && !element("row-2").exists && element("row-3").exists) }
        test "archive from a child id" { swipe("title-1", "archive"); expect(state("archived") == [1] && count(state("items")) == 3) }
        test "unknown option" { swipe("row-1", "pin") }
        test "no reveal" { swipe("nothing", "delete") }
        """, to: folder)
        let report = try LoomDeveloperTools().test(folder.appendingPathComponent("rows.loom"))
        let errors = Dictionary(uniqueKeysWithValues: report.tests.map { ($0.name, $0.error) })
        XCTAssertEqual(errors["delete"], .some(nil))
        XCTAssertEqual(errors["archive from a child id"], .some(nil))
        XCTAssertEqual(errors["unknown option"], "#row-1 has no swipe action \"pin\"; its actions: archive, delete")
        XCTAssertEqual(errors["no reveal"]??.hasPrefix("cannot swipe #nothing: no element has this id."), true)
    }

    func testTapTypeAndFocusSayWhyTheyCannotAct() throws {
        let folder = try temporaryFolder()
        try write("far.loom", """
        state name = ""
        state on = false
        VStack(spacing: 0) {
            Text("label").id("label")
            Text("ghost").opacity(0).onTap { on = true }.id("ghost")
            TextField("Name", text: $name).disabled(true).id("locked")
            ScrollView {
                VStack { Rect().frame(height: 150); Button("Inside") { on = true }.id("inside") }
            }.frame(height: 100).id("list")
            Rect().frame(height: 600)
            Button("Far") { on = true }.id("far")
        }
        """, to: folder)
        try write("far.mock.json", "{\"width\": 300, \"height\": 300}\n", to: folder)
        try write("far.test.loom", """
        test "missing" { tap("nope") }
        test "far" { tap("far") }
        test "clipped" { tap("inside") }
        test "label" { tap("label") }
        test "ghost" { tap("ghost") }
        test "type label" { type("label", "x") }
        test "type locked" { type("locked", "x") }
        test "focus far" { focus("far") }
        """, to: folder)
        let report = try LoomDeveloperTools().test(folder.appendingPathComponent("far.loom"))
        let errors = Dictionary(uniqueKeysWithValues: report.tests.map { ($0.name, $0.error ?? "") })
        XCTAssertTrue(errors["missing"]!.hasPrefix("cannot tap #nope: no element has this id."), errors["missing"]!)
        XCTAssertTrue(errors["far"]!.hasPrefix("cannot tap #far: it is outside the 300×300 viewport"), errors["far"]!)
        XCTAssertTrue(errors["clipped"]!.hasPrefix("cannot tap #inside: it is clipped by #list"), errors["clipped"]!)
        XCTAssertTrue(errors["label"]!.hasPrefix("cannot tap #label: it does not respond to taps"), errors["label"]!)
        XCTAssertEqual(errors["ghost"], "cannot tap #ghost: it is hidden or fully transparent")
        XCTAssertEqual(errors["type label"], "cannot type into #label: it is not a TextField or SearchField")
        XCTAssertEqual(errors["type locked"], "cannot type into #locked: it is disabled")
        XCTAssertTrue(errors["focus far"]!.hasPrefix("cannot focus #far: it is outside the 300×300 viewport"), errors["focus far"]!)
    }

    func testATestBodyNamesTheUnsupportedStatement() {
        XCTAssertThrowsError(try LoomFixtureBlock.parse("test \"t\" {\n    let w = 3\n    expect(w == 3)\n}", keyword: "test")) { error in
            let error = error as? CompileError
            XCTAssertEqual(error?.line, 2)
            XCTAssertEqual(error?.message.hasPrefix("a test takes only command calls such as set(…), tap(…) and expect(…); `let` is not supported."), true)
        }
        XCTAssertThrowsError(try LoomFixtureBlock.parse("test \"t\" { items = 3 }", keyword: "test")) { error in
            XCTAssertEqual((error as? CompileError)?.message, "expected '(' after items: each step of a test is a command call such as tap(\"id\") or expect(…)")
        }
    }

    func testDiffRejectsInvalidTolerancesAndKeepsFractionalPoints() throws {
        let folder = try temporaryFolder()
        try write("before.json", #"[{"frame":[0,0,10,10]}]"#, to: folder)
        try write("after.json", #"[{"frame":[0.5,0,10,10]}]"#, to: folder)
        let cli = LoomDeveloperCommand(currentDirectory: folder)
        let args = ["diff", "before.json", "after.json"]
        XCTAssertEqual((cli.run(args).payload["changes"] as? [[String: Any]])?.count, 1)
        XCTAssertEqual((cli.run(args + ["--points", "0.5"]).payload["changes"] as? [[String: Any]])?.count, 0)
        for value in ["nan", "inf", "-1", "abc"] {
            let result = cli.run(args + ["--points", value])
            XCTAssertFalse(result.ok)
            XCTAssertTrue(result.message.contains("--points"))
        }
        for value in ["-1", "0.5"] {
            let result = cli.run(args + ["--color", value])
            XCTAssertFalse(result.ok)
            XCTAssertTrue(result.message.contains("--color"))
        }
    }

    func testNewWritesIntoTheFolderOfItsPath() throws {
        let folder = try temporaryFolder()
        try FileManager.default.createDirectory(at: folder.appendingPathComponent("screens"), withIntermediateDirectories: true)
        let cli = LoomDeveloperCommand(currentDirectory: folder)
        let created = cli.run(["new", "screen", "screens/orders.list"])
        XCTAssertTrue(created.ok, created.message)
        for name in ["orders.list.loom", "orders.list.test.loom", "orders.list.mock.json"] {
            XCTAssertTrue(FileManager.default.fileExists(atPath: folder.appendingPathComponent("screens/\(name)").path), name)
        }
        XCTAssertTrue(cli.run(["test", "screens/orders.list.loom"]).ok)
        XCTAssertTrue(cli.run(["new", "screen", "missing/deeper/orders"]).ok)
        XCTAssertTrue(FileManager.default.fileExists(atPath: folder.appendingPathComponent("missing/deeper/orders.loom").path))
        XCTAssertTrue(cli.run(["new", "screen", "plain"]).message.hasPrefix("Created plain.loom, plain.test.loom"))
    }

    func testDeveloperCommandSharesPreludeContractsAndProfileDocsWithPortableCLI() throws {
        let folder = try temporaryFolder()
        try write("prelude.loom", "component Chip(title) { Text(title).id(\"chip\") }\n", to: folder)
        try write("card.loom", "VStack { Chip(title: \"Ready\").id(\"card\") }\n", to: folder)
        let cli = LoomDeveloperCommand(currentDirectory: folder)

        XCTAssertFalse(cli.run(["check", "card.loom"]).ok)
        let checked = cli.run(["check", "card.loom", "--prelude", "prelude.loom"])
        XCTAssertTrue(checked.ok, checked.message)

        let edited = cli.run(["ast", "card.loom", #"[{"op":"addModifier","element":"card","value":"padding(6)"}]"#, "--prelude", "prelude.loom"])
        XCTAssertTrue(edited.ok, edited.message)
        XCTAssertTrue((edited.payload["source"] as? String)?.contains(".padding(6)") == true)

        let screens = folder.appendingPathComponent("packages/App/Sources/App/Loom")
        try FileManager.default.createDirectory(at: screens, withIntermediateDirectories: true)
        try write("home.loom", "VStack { Chip(title: \"Home\") }\n", to: screens)
        let graph = cli.run(["graph", "Chip", "--repo", folder.path, "--prelude", "prelude.loom"])
        XCTAssertTrue(graph.ok, graph.message)
        XCTAssertEqual((graph.payload["users"] as? [[String: Any]])?.compactMap { $0["screen"] as? String }, ["home"])

        let catalog = #"""
        {"Action":{"family":"test","version":1,"summary":"","parameters":["h = 32"],"sample":"","variants":["h: 48"],
         "ids":["press"],"roles":["button"],"events":{"open":[0]},"sizes":{"press":{"height":"h"}}}}
        """#
        let skin = #"component Action(h = 32) { Text("Open").frame(height: h).id("press").accessibility(role: "button").onTap { emit("open") } }"#
        try write("contracts.json", catalog, to: folder)
        try write("skin.loom", skin, to: folder)
        let passed = cli.run(["contract-test", "Action", "--contracts", "contracts.json", "--prelude", "skin.loom"])
        XCTAssertTrue(passed.ok, passed.message)
        XCTAssertEqual(passed.payload["checked"] as? Int, 1)
        let unknown = cli.run(["contract-test", "Missing", "--contracts", "contracts.json", "--prelude", "skin.loom"])
        XCTAssertFalse(unknown.ok)
        XCTAssertTrue(unknown.message.contains("Unknown component Missing"), unknown.message)

        let profile = LoomHostProfile(
            name: "ChipHost",
            prelude: { "component Chip(title) { Text(title).id(\"chip\") }\n" },
            preludeDocs: { "# Chip prelude\n\nUse `Chip(title)` for labels.\n" },
            libraries: { .standard }
        )
        let profileDir = folder.appendingPathComponent("chip-profile")
        try LoomHostProfileFile.write(profile, to: profileDir)
        let docsPrelude = cli.run(["docs", "prelude", "--profile", profileDir.path, "--json"])
        XCTAssertTrue(docsPrelude.ok, docsPrelude.message)
        XCTAssertTrue((docsPrelude.payload["text"] as? String)?.contains("Chip(title)") == true)
        var referenceText = ""
        for part in 1...8 where !referenceText.contains("Chip(") {
            let args = part == 1 ? ["docs", "reference", "--prelude", "prelude.loom", "--json"] : ["docs", "reference", "\(part)", "--prelude", "prelude.loom", "--json"]
            let page = cli.run(args)
            if page.ok, let text = page.payload["text"] as? String { referenceText += text }
        }
        XCTAssertTrue(referenceText.contains("Chip("))

        let badNew = cli.run(["new"])
        XCTAssertFalse(badNew.ok)
        XCTAssertTrue(badNew.message.contains("wrong number of arguments"), badNew.message)
    }
}
