import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class AsyncCompilerTests: XCTestCase {
    private func testLibraries() -> LoomLibraries {
        let api = LoomLibrary(name: "api", summary: "Test async API.", functions: [
            LoomFunction("secret", [], kind: .async, access: .app, summary: "App-only async."),
            LoomFunction("ping", [], kind: .action, access: .public, summary: "Sync action."),
            LoomFunction("confirm", ["event", "title", "text"], kind: .action, access: .user, summary: "Legacy event confirm."),
            LoomFunction("confirm", ["title", "text"], kind: .async, access: .user, summary: "Async confirm."),
        ])
        return LoomLibraries.standard.merged(with: LoomLibraries([api]))
    }

    private func compile(_ source: String) throws -> Document { try LoomCompiler.compile(source, libraries: testLibraries()) }

    func testFunctionUsesDistinguishOverloads() throws {
        let doc = try compile("""
        import api
        on confirmed(ok) { api.ping() }
        on go() {
            if true {
                api.confirm("confirmed", "T", "B")
                let ok = await api.confirm("T", "B")
            }
        }
        Text("test")
        """)
        let uses = try XCTUnwrap(doc.functionUses)
        XCTAssertEqual(Set(uses.filter { $0.0 == "api.confirm" }.compactMap { $0.1 }), [.async, .action])
        let libs = testLibraries()
        XCTAssertNil(libs.violation(doc, trust: .user))
        for call in ["await api.secret()", "if false { await api.secret() }"] {
            let secret = try compile("import api\non go() { api.ping() \(call) }\nText(\"test\")")
            XCTAssertTrue(try XCTUnwrap(libs.violation(secret, trust: .user)).contains("api.secret needs app access"), call)
        }
    }

    func testAPageSaysWhetherItsActionsWait() throws {
        let libs = testLibraries()
        func page(_ call: String) throws -> Document { try compile("import api\non go() { \(call) }\nText(\"ok\")") }
        let sync = try page("api.ping()"), waits = try page("await api.secret()")
        XCTAssertFalse(sync.hasAsyncActions)
        XCTAssertTrue(libs.resolve(sync, trust: .user).asyncAllowed.isEmpty)
        XCTAssertTrue(waits.hasAsyncActions)
        XCTAssertTrue(try Document(data: waits.encoded()).hasAsyncActions)
        XCTAssertEqual(libs.resolve(waits, trust: .user).asyncAllowed, [false])
        XCTAssertTrue(try XCTUnwrap(libs.violation(waits, trust: .user)).contains("needs app access"))
    }
}
