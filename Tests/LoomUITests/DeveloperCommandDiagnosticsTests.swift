import AppKit
@testable import LoomCore
import LoomCompiler
@_spi(LoomDesktop) @testable import LoomTools
import LoomUI
import XCTest

final class DeveloperCommandDiagnosticsTests: XCTestCase {
    private func workspace() throws -> URL {
        let url = try temporaryFolder()
        return url
    }

    private func write(_ name: String, _ source: String, to folder: URL) throws {
        try source.write(to: folder.appendingPathComponent(name), atomically: true, encoding: .utf8)
    }

    private func brokenScreen() throws -> URL {
        let folder = try workspace()
        try write("a.screen.loom", "state status = 1\n\nVStack {\n    Progress(Double(status) / 3.0)\n}\n", to: folder)
        try write("a.screen.mock.json", "{\"scenarios\": {\"dark\": {\"theme\": \"dark\"}}}\n", to: folder)
        try write("a.screen.test.loom", "test \"t\" { expect(true) }\n", to: folder)
        return folder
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

    func testSwipeRunsTheRowsRevealAction() throws {
        let folder = try workspace()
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

    func testAScenarioSwipesAndMovesARowOfALazyList() throws {
        let folder = try workspace()
        try write("lazy.loom", """
        state log = "none"
        ScrollView {
            List {
                for n in range(0, 200) key n {
                    Text("Item \\(n)").padding(12).id("item-\\(n)")
                        .reveal(trailing: [["id": "delete", "title": "Delete"]]) { log = "\\(action) \\(n)" }
                }.onMove { log = "moved \\(from) \\(to)" }
            }
        }.frame(height: 200)
        """, to: folder)
        let tools = LoomDeveloperTools()
        let document = try tools.compile(folder.appendingPathComponent("lazy.loom"))
        func log(_ actions: [[String: Value]]) throws -> String? {
            var scenario = LoomScenario()
            scenario.actions = actions.map { .record($0) }
            let session = try tools.makeSession(document, scenario: scenario)
            try session.playScenario()
            return session.view.runtime.value(of: "log")?.text
        }
        XCTAssertEqual(try log([["swipe": .list([.string("item-1"), .string("delete")])]]), "delete 1")
        XCTAssertEqual(try log([["move": .list([.string("item-0"), .int(3)])]]), "moved 0 3")
        XCTAssertEqual(try log([["scroll": .int(1500)], ["move": .list([.string("item-35"), .int(0)])]]), "moved 35 0")
        XCTAssertThrowsError(try log([["move": .list([.string("item-0"), .int(500)])]])) {
            XCTAssertEqual(String(describing: $0), "cannot move #item-0: index 500 is outside 0…199, where its row can move")
        }
    }

    func testTapTypeAndFocusSayWhyTheyCannotAct() throws {
        let folder = try workspace()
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
}
