import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomTools

extension UserPreludeTests {
    func cacheFile(of id: String, signer: LoomOverrideSigner? = nil) throws -> URL? {
        let signer = signer ?? LoomOverrideSigner { [key] in key }
        return try FileManager.default.contentsOfDirectory(at: cacheDirectory, includingPropertiesForKeys: nil).first {
            guard $0.pathExtension == "loomc" else { return false }
            let copy = try readCopy($0), sidecar = try Data(contentsOf: LoomScreenResolver.signatureURL($0))
            return signer.verify(fileName: $0.lastPathComponent, data: copy.json, sidecar: sidecar) == .signed && copy.header["id"] as? String == id
        }
    }

    func readCopy(_ url: URL) throws -> (header: [String: Any], json: Data, body: Data) {
        let data = try Data(contentsOf: url), end = 4 + data.prefix(4).reduce(0) { $0 << 8 | Int($1) }
        let json = data.subdata(in: 4..<end)
        return (try XCTUnwrap(JSONSerialization.jsonObject(with: json) as? [String: Any]), json, data.subdata(in: end..<data.count))
    }

    func testACachedWarmReadsOnlyHeadersAndTheFirstOpenVerifiesTheBody() throws {
        try writeComponents("let pageInset = 40")
        _ = install(LoomUserPrelude())
        guard let url = try cacheFile(of: "settings.main") else { return XCTFail("no cached copy") }
        var data = try Data(contentsOf: url)
        data[data.count - 1] ^= 0xff
        try data.write(to: url)
        let (store, resolver) = try installed(components: nil)
        XCTAssertEqual(store.status(id: "settings.main"), .applied, "the warm-up trusts the signed header and leaves the body for the first open")
        let bundled = try bundled("settings.main")
        let counts = try counted(store) {
            XCTAssertEqual(resolver.resolve(id: "settings.main", bundled: bundled).1, .userPreludeFallback(componentsFile, LoomUserPrelude.missingReason))
        }
        XCTAssertEqual(counts.verifications, 1)
        XCTAssertEqual(counts.decodes, 0, "a body that doesn't match its signed hash is never decoded")
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "40")
    }

    func testAForgedHeaderIsNeverTrusted() throws {
        try writeComponents("let pageInset = 40")
        _ = install(LoomUserPrelude())
        guard let url = try cacheFile(of: "settings.main") else { return XCTFail("no cached copy") }
        var (header, _, body) = try readCopy(url)
        header["failure"] = "forged"
        header["modules"] = ["/dev/zero": "0"]
        let json = try JSONSerialization.data(withJSONObject: header, options: [.sortedKeys])
        try (Data((0..<4).map { UInt8(json.count >> (24 - 8 * $0) & 0xff) }) + json + body).write(to: url)
        let compiles = counter.counts.background
        let (store, resolver) = try installed(components: nil)
        XCTAssertEqual(store.status(id: "settings.main"), .applied)
        XCTAssertEqual(counter.counts.background, compiles + 1, "an unsigned header is ignored and the screen compiles again")
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).0), "40")
    }

    func testACachedWarmUpRunsOnOneWorkerAndCompilesMayUseMore() throws {
        try writeComponents("let pageInset = 40\nlet rowInset = 9")
        final class Threads {
            private let lock = NSLock()
            private var seen: Set<ObjectIdentifier> = []
            func note() {
                lock.lock()
                seen.insert(ObjectIdentifier(Thread.current))
                lock.unlock()
            }
            var count: Int {
                lock.lock()
                defer { lock.unlock() }
                return seen.count
            }
        }
        func warm() -> Int {
            let threads = Threads()
            let store = LoomUserPrelude()
            store.maxConcurrent = 4
            _ = install(store, screens: { [weak self] completion in
                completion(self?.screens()?.map { screen in
                    LoomUserPrelude.Screen(id: screen.id, servedKey: screen.servedKey) {
                        threads.note()
                        return screen.source()
                    }
                })
            })
            return threads.count
        }
        _ = warm()
        XCTAssertEqual(warm(), 1, "with every screen cached the warm-up stays on one thread")
    }

    func testOpenScreensAreDecodedOffTheMainThreadBeforeTheyAreDelivered() throws {
        try writeComponents("let pageInset = 40")
        _ = install(LoomUserPrelude())
        let store = LoomUserPrelude()
        store.subscribedIDs = { ["settings.main"] }
        let resolver = install(store)
        XCTAssertEqual(store.counters.prewarms, 1)
        XCTAssertEqual(store.retainedDocuments.count, 1)
        let bundled = try bundled("settings.main")
        let counts = try counted(store) {
            XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: bundled).0), "40")
        }
        XCTAssertEqual(counts, LoomUserPrelude.Counters(lookups: 1, reads: 0, verifications: 0, decodes: 0, contractChecks: 1))
    }

    func testOpeningAScreenPrewarmsTheScreensItNames() throws {
        let main = "state on = false\nstate next = \"\"\nText(pageInset).onTap { next = \"settings.rows\" }"
        sources["settings.main"] = main
        servedSources["settings.main"] = main
        let (store, resolver) = try installed(components: "let pageInset = 40\nlet rowInset = 9")
        _ = resolver.resolve(id: "settings.main", bundled: try bundled("settings.main"))
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(store.counters.prewarms, 1)
        XCTAssertEqual(store.retainedDocuments.count, 2)
        let rows = try bundled("settings.rows")
        let counts = try counted(store) {
            XCTAssertEqual(text(resolver.resolve(id: "settings.rows", bundled: rows).0), "9")
        }
        XCTAssertEqual(counts.reads, 0)
        XCTAssertEqual(counts.decodes, 0, "the named screen was decoded ahead of its first open")
    }

    func testARepeatedOpenSkipsTheChildScanUntilANamedScreenChangesOrLeavesMemory() throws {
        let main = "state on = false\nstate next = \"\"\nText(pageInset).onTap { next = \"settings.rows\" }"
        sources["settings.main"] = main
        servedSources["settings.main"] = main
        let (store, resolver) = try installed(components: "let pageInset = 40\nlet rowInset = 9")
        let opened = try bundled("settings.main")
        func scans(_ document: Document? = nil) -> Int {
            let before = store.childScanCount
            _ = resolver.resolve(id: "settings.main", bundled: document ?? opened)
            XCTAssertTrue(store.waitUntilIdle())
            return store.childScanCount - before
        }
        XCTAssertEqual(scans(), 1)
        XCTAssertEqual(store.counters.prewarms, 1)
        XCTAssertEqual(scans(), 1, "the first open after the prewarm finds every named screen in memory")
        XCTAssertEqual(scans(), 0, "later opens skip the scan")
        XCTAssertEqual(scans(), 0)
        sources["settings.rows"] = "state query = \"\"\nInset { Text(rowInset + 2) }"
        store.refresh(ids: ["settings.rows"])
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(scans(), 1, "a changed named screen is scanned and prewarmed again")
        XCTAssertEqual(store.counters.prewarms, 2)
        XCTAssertEqual(scans(), 1)
        XCTAssertEqual(scans(), 0)
        LoomUserPrelude.purgeRetained()
        XCTAssertEqual(scans(), 1, "documents dropped under memory pressure are prewarmed again")
        XCTAssertEqual(store.counters.prewarms, 3)
        XCTAssertEqual(scans(), 1)
        XCTAssertEqual(scans(try bundled("settings.main")), 1, "a different bundled document is scanned")
        let rows = try bundled("settings.rows")
        let counts = try counted(store) {
            XCTAssertEqual(text(resolver.resolve(id: "settings.rows", bundled: rows).0), "11")
        }
        XCTAssertEqual(counts.decodes, 0)
    }

    func testPrewarmingNeverEvictsAnOpenedScreen() throws {
        let main = "state on = false\nstate next = \"\"\nText(pageInset).onTap { next = \"settings.rows\" }"
        sources["settings.main"] = main
        servedSources["settings.main"] = main
        try writeComponents("let pageInset = 40\nlet rowInset = 9")
        let store = LoomUserPrelude()
        store.retainedCount = 1
        let resolver = install(store)
        let bundled = try bundled("settings.main")
        _ = resolver.resolve(id: "settings.main", bundled: bundled)
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(store.counters.prewarms, 0)
        let counts = try counted(store) { _ = resolver.resolve(id: "settings.main", bundled: bundled) }
        XCTAssertEqual(counts.decodes, 0)
    }

    func testPrewarmedScreensFollowSourceComponentsAndSkinChanges() throws {
        let main = "state on = false\nstate next = \"\"\nText(pageInset).onTap { next = \"settings.rows\" }"
        sources["settings.main"] = main
        servedSources["settings.main"] = main
        let (store, resolver) = try installed(components: "let pageInset = 40\nlet rowInset = 9")
        let opened = try bundled("settings.main")
        let rows = try bundled("settings.rows")
        func prewarm() {
            _ = resolver.resolve(id: "settings.main", bundled: opened)
            XCTAssertTrue(store.waitUntilIdle())
        }
        prewarm()
        sources["settings.rows"] = "state query = \"\"\nInset { Text(rowInset + 1) }"
        store.refresh(ids: ["settings.rows"])
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(text(resolver.resolve(id: "settings.rows", bundled: rows).0), "10", "a changed source replaces the prewarmed copy")
        prewarm()
        try writeComponents("let pageInset = 40\nlet rowInset = 5")
        store.componentsChanged()
        XCTAssertEqual(store.retainedDocuments.count, 0)
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(text(resolver.resolve(id: "settings.rows", bundled: rows).0), "6")
        try FileManager.default.removeItem(at: componentsFile)
        activateSkin(prelude.replacingOccurrences(of: "rowInset = 14", with: "rowInset = 2"))
        settle(store) { $0.componentsChanged() }
        prewarm()
        XCTAssertEqual(text(resolver.resolve(id: "settings.rows", bundled: rows).0), "3", "a skin switch drops every prewarmed copy")
    }

    func testAScreenTheSkinCompilesUnchangedKeepsTheBundledDocument() throws {
        let skinned = prelude.replacingOccurrences(of: "component Inset() { VStack", with: "component Inset() {  VStack")
        XCTAssertNotEqual(skinned, prelude)
        activateSkin(skinned)
        let before = counter.counts.background
        let (store, resolver) = try installed(components: nil)
        XCTAssertEqual(counter.counts.background, before + 1, "the screen that names the changed component compiles once")
        XCTAssertEqual(store.status(id: "settings.rows"), .applied)
        let rows = try bundled("settings.rows")
        let counts = try counted(store) {
            let (document, origin) = resolver.resolve(id: "settings.rows", bundled: rows)
            XCTAssertEqual(origin, .bundled)
            XCTAssertTrue(document.identityToken === rows.identityToken)
        }
        XCTAssertEqual(counts, LoomUserPrelude.Counters(lookups: 1), "an unchanged screen is never read, verified, decoded or checked")
        XCTAssertEqual(store.retainedDocuments.count, 0)
        let compiles = counter.counts.background
        let restarted = LoomUserPrelude()
        let again = install(restarted)
        XCTAssertEqual(counter.counts.background, compiles, "the cache remembers that the skin leaves the screen unchanged")
        XCTAssertEqual(again.resolve(id: "settings.rows", bundled: rows).1, .bundled)
    }

    func testPreludeTextsHashOnceAndPackWithoutChangingTheirText() throws {
        let text = String(repeating: prelude + "\n", count: 400)
        let packed = LoomPreludeText(text)
        XCTAssertEqual(packed.digest(after: "skin-v2\n"), LoomOverrideRecord.sha256("skin-v2\n" + text))
        packed.pack()
        #if canImport(Darwin)
        if #available(macOS 10.15, *) {
            XCTAssertTrue(packed.isPacked)
            XCTAssertLessThan(packed.residentBytes, text.utf8.count / 4)
        }
        #endif
        XCTAssertEqual(packed.text, text)
        XCTAssertEqual(packed.digest(after: "skin-v2\n"), LoomOverrideRecord.sha256("skin-v2\n" + text))
        XCTAssertEqual(packed.digest(after: "other\n"), LoomOverrideRecord.sha256("other\n" + text))
    }

    func testASkinWarmUpPacksItsPreludes() throws {
        let store = LoomUserPrelude()
        let filler = (0..<400).map { "let filler\($0) = \($0)" }.joined(separator: "\n")
        let skin = skin(prelude + "\n" + filler, protected: prelude + "\n" + filler, inset: 31, isProtected: { $0 == "settings.rows" })
        LoomScreenResolver.activeSkin = { skin }
        let resolver = install(store)
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).0), "31")
        #if canImport(Darwin)
        if #available(macOS 10.15, *) {
            XCTAssertEqual(skin.preludeText?.isPacked, true)
            XCTAssertEqual(skin.protectedPreludeText?.isPacked, true)
        }
        #endif
        sources["settings.main"] = "state on = false\nText(pageInset + 1)"
        store.refresh(ids: ["settings.main"])
        XCTAssertTrue(store.waitUntilIdle())
        XCTAssertEqual(text(resolver.resolve(id: "settings.main", bundled: try bundled("settings.main")).0), "32", "a packed prelude still compiles a changed screen")
    }
}
