import XCTest
@testable import LoomCompiler
import LoomCore

final class HostModuleTests: XCTestCase {
    func testBuiltInModulesMatchTheCompilerSources() throws {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        for name in LoomBuiltinModules.names {
            let file = root.appendingPathComponent("Sources/LoomCompiler/Docs/modules/\(name.dropFirst(5)).loom")
            XCTAssertEqual(try Data(contentsOf: file), Data(try XCTUnwrap(LoomBuiltinModules.text(name)).utf8))
        }
        XCTAssertNil(LoomBuiltinModules.text("loom:../vec2"))
    }

    func testRegisteredHostModuleResolvesWithoutAFileResolver() throws {
        LoomHostModules.register("probehost:greeting", text: "func greet(name) = \"Hi, \" + name\n")
        let runtime = try loomRuntime(#"""
        import "probehost:greeting"
        state name = "Ann"
        state output = nil
        on run() { output = greet(name) }
        VStack {}
        """#)
        XCTAssertTrue(runtime.handle("run", []))
        XCTAssertEqual(runtime.value(of: "output"), .string("Hi, Ann"))
        XCTAssertTrue(LoomBuiltinModules.hostNames.contains("probehost:greeting"))
    }

    func testAliasedHostModuleAndUnknownHostPath() throws {
        LoomHostModules.register("probehost:math", text: "func twice(x) = x * 2\n")
        let runtime = try loomRuntime(#"""
        import m from "probehost:math"
        state output = nil
        on run() { output = m.twice(21) }
        VStack {}
        """#)
        XCTAssertTrue(runtime.handle("run", []))
        XCTAssertEqual(runtime.value(of: "output"), .int(42))
        XCTAssertThrowsError(try LoomCompiler.compile("import \"probehost:missing\"\nVStack {}"))
    }

    func testReRegisteringChangesTheModuleAndTheBuildIdentity() throws {
        LoomHostModules.register("probehost:value", text: "func value() = 1\n")
        let tool = URL(fileURLWithPath: "/usr/bin/true")
        let before = LoomScreenBuild.identity(tool: tool, prelude: nil)
        LoomHostModules.register("probehost:value", text: "func value() = 2\n")
        XCTAssertNotEqual(before, LoomScreenBuild.identity(tool: tool, prelude: nil))
        let runtime = try loomRuntime(#"""
        import "probehost:value"
        state output = nil
        on run() { output = value() }
        VStack {}
        """#)
        XCTAssertTrue(runtime.handle("run", []))
        XCTAssertEqual(runtime.value(of: "output"), .int(2))
    }

    func testHostPathsNeedASchemeOtherThanLoom() {
        XCTAssertFalse(LoomHostModules.isHostPath("loom:custom"))
        XCTAssertFalse(LoomHostModules.isHostPath("./dates.loom"))
        XCTAssertFalse(LoomHostModules.isHostPath("probehost:"))
        XCTAssertTrue(LoomHostModules.isHostPath("telegram:dates"))
    }

    func testReplacingToolingKeepsTheRestOfTheProfile() {
        var profile = LoomHostProfile(name: "host", prelude: { nil }, libraries: { LoomLibraries.standard })
        profile.referencePrelude = { "component Reference() { Text(\"r\") }" }
        profile.previewSkins = ["night": { LoomHostProfile.engine }]
        let changed = profile.with(tooling: LoomHostTooling(stringsPath: "Strings.plist"))
        XCTAssertEqual(changed.tooling.stringsPath, "Strings.plist")
        XCTAssertEqual(changed.referencePrelude?(), "component Reference() { Text(\"r\") }")
        XCTAssertEqual(changed.previewSkins.keys.sorted(), ["night"])
    }

    func testGrantedLibrariesKeepRefusingSensitiveFunctions() {
        let function = LoomFunction("signOut", [], kind: .action, sensitive: .sessions, summary: "Signs out.")
        let host = LoomLibraries([LoomLibrary(name: "account", summary: "Account", functions: [function])]).refusingSensitive()
        let granted = host.granted(["account.signOut"])
        XCTAssertTrue(granted.refusesSensitive)
        XCTAssertNotNil(granted.refusal("account.signOut", function))
    }
}
