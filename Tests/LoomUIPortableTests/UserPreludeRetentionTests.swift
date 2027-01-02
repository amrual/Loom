import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomTools

extension UserPreludeTests {
    var componentsFile: URL { directory.appendingPathComponent("components.loom") }

    func counted(_ store: LoomUserPrelude, _ body: () throws -> Void) rethrows -> LoomUserPrelude.Counters {
        let before = store.counters
        try body()
        let after = store.counters
        return LoomUserPrelude.Counters(lookups: after.lookups - before.lookups, reads: after.reads - before.reads,
                                        verifications: after.verifications - before.verifications, decodes: after.decodes - before.decodes,
                                        contractChecks: after.contractChecks - before.contractChecks)
    }

    func testRepeatedOpensShareOneVerifiedDecodedDocument() throws {
        let (store, resolver) = try installed()
        let bundled = try bundled("settings.main")
        var documents: [Document] = []
        let counts = try counted(store) {
            for _ in 0..<6 {
                let (document, origin) = resolver.resolve(id: "settings.main", bundled: bundled)
                XCTAssertEqual(origin, .userPrelude(componentsFile))
                documents.append(document)
            }
        }
        XCTAssertEqual(counts, LoomUserPrelude.Counters(lookups: 6, reads: 1, verifications: 1, decodes: 1, contractChecks: 1))
        XCTAssertTrue(documents.allSatisfy { $0.identityToken === documents[0].identityToken }, "every open gets the same decoded document, so its prepared kernels stay warm")
        XCTAssertEqual(text(documents[0]), "40")
        XCTAssertEqual(store.retainedDocuments.count, 1)
    }

    func testAnotherServedDocumentIsCheckedAgainWithoutDecoding() throws {
        let (store, resolver) = try installed()
        _ = resolver.resolve(id: "settings.main", bundled: try bundled("settings.main"))
        let counts = try counted(store) {
            XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).1, .userPrelude(componentsFile))
        }
        XCTAssertEqual(counts, LoomUserPrelude.Counters(lookups: 1, reads: 0, verifications: 0, decodes: 0, contractChecks: 1))
        servedSources["settings.main"] = "state on = false\nstate extra = 1\nText(pageInset)"
        let grown = try bundled("settings.main")
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: grown).1, .userPreludeFallback(componentsFile, "missing state: extra"), "a retained document still meets the contract of the document it replaces")
    }

    func testTheComponentsFileReplacesRetainedDocuments() throws {
        let (store, resolver) = try installed()
        let bundled = try bundled("settings.main")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "40")
        try writeComponents("let pageInset = 30")
        store.componentsChanged()
        XCTAssertEqual(store.retainedDocuments.count, 0)
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "30")
        try FileManager.default.removeItem(at: componentsFile)
        settle(store) { $0.componentsChanged() }
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).0, bundled)
        XCTAssertEqual(store.retainedDocuments.count, 0)
    }

    func testASourceChangeReplacesTheRetainedDocument() throws {
        let (store, resolver) = try installed()
        let bundled = try bundled("settings.main")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "40")
        sources["settings.main"] = "state on = false\nText(pageInset + 1)"
        store.refresh(ids: ["settings.main"])
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(store.retainedDocuments.count, 0, "the new copy drops the old document")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "41")
    }

    func testAServedScreenChangeIsNotAnsweredFromRetainedDocuments() throws {
        let (store, resolver) = try installed()
        let bundled = try bundled("settings.main")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "40")
        served["settings.main"] = "update-1"
        sources["settings.main"] = "state on = false\nText(pageInset * 2)"
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).1, .userPreludeFallback(componentsFile, LoomUserPrelude.changedReason))
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "80")
    }

    func testASkinSwitchReplacesRetainedDocuments() throws {
        let (store, resolver) = try installed(components: nil)
        let bundled = try bundled("settings.main")
        func apply(_ inset: Int) {
            activateSkin(inset: inset)
            settle(store) { $0.componentsChanged() }
        }
        apply(23)
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "23")
        let counts = try counted(store) {
            XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "23")
        }
        XCTAssertEqual(counts.decodes, 0)
        apply(16)
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "16")
        LoomScreenResolver.activeSkin = nil
        settle(store) { $0.componentsChanged() }
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).0, bundled)
        XCTAssertEqual(store.retainedDocuments.count, 0)
    }

    func testRetentionIsBoundedAndEvictedDocumentsAreDecodedAgain() throws {
        try writeComponents("let pageInset = 40")
        let store = LoomUserPrelude()
        store.retainedCount = 1
        let resolver = install(store)
        let main = try bundled("settings.main"), rows = try bundled("settings.rows")
        _ = resolver.resolve(id: "settings.main", bundled: main)
        _ = resolver.resolve(id: "settings.rows", bundled: rows)
        XCTAssertEqual(store.retainedDocuments.count, 1)
        let counts = try counted(store) { _ = resolver.resolve(id: "settings.main", bundled: main) }
        XCTAssertEqual(counts.verifications, 1, "an evicted copy is verified again before it is decoded")
        XCTAssertEqual(counts.decodes, 1)
        let small = LoomUserPrelude()
        small.retainedBytes = 1
        let other = install(small)
        XCTAssertEqual(text(other.resolve(id: "settings.main", bundled: main).0), "40")
        XCTAssertEqual(small.retainedDocuments.count, 0, "a document over the byte budget is shown but not kept")
    }

    func testAnInstalledStoreIsFreedWithTheResolverThatUsesIt() throws {
        try writeComponents("let pageInset = 40")
        weak var kept: LoomUserPrelude?
        try {
            let store = LoomUserPrelude()
            kept = store
            let resolver = install(store)
            XCTAssertTrue(resolver.userPrelude === store)
            XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).0), "40")
        }()
        let deadline = Date().addingTimeInterval(10)
        while kept != nil, Date() < deadline { Thread.sleep(forTimeInterval: 0.01) }
        XCTAssertNil(kept)
    }

    func testMemoryPressureDropsRetainedDocuments() throws {
        let (store, resolver) = try installed()
        let main = try bundled("settings.main")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: main).0), "40")
        XCTAssertEqual(store.retainedDocuments.count, 1)
        LoomUserPrelude.purgeRetained()
        XCTAssertEqual(store.retainedDocuments.count, 0)
        XCTAssertEqual(store.retainedDocuments.cost, 0)
        let counts = try counted(store) { XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: main).0), "40") }
        XCTAssertEqual(counts.decodes, 1)
    }

    func testACopyChangedOnDiskAfterItsFirstLoadIsNeverDecoded() throws {
        try writeComponents("let pageInset = 40")
        let store = LoomUserPrelude()
        store.retainedCount = 0
        let resolver = install(store)
        let main = try bundled("settings.main")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: main).0), "40")
        for name in try FileManager.default.contentsOfDirectory(atPath: cacheDirectory.path) where name.hasSuffix(".loomc") {
            let url = cacheDirectory.appendingPathComponent(name)
            var data = try Data(contentsOf: url)
            data.append(0)
            try data.write(to: url)
        }
        XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: main).1, .userPreludeFallback(componentsFile, LoomUserPrelude.missingReason))
        XCTAssertTrue(store.waitUntilIdle())
    }

    func testThemeImageNamesAreScannedOncePerDocument() throws {
        var document = try LoomCompiler.compile("VStack { Image(\"icon.one\")\nImage(\"icon.two\") }", trust: .app)
        XCTAssertEqual(LoomThemeImages.names(in: document), ["icon.one", "icon.two"])
        let copy = document
        XCTAssertTrue(copy.identityToken === document.identityToken)
        XCTAssertEqual(LoomThemeImages.names(in: copy), ["icon.one", "icon.two"])
        document = try LoomCompiler.compile("VStack { Image(\"icon.one\")\nImage(\"icon.three\") }", trust: .app)
        XCTAssertFalse(copy.identityToken === document.identityToken)
        XCTAssertEqual(LoomThemeImages.names(in: document), ["icon.one", "icon.three"], "a changed document scans again")
    }
}
