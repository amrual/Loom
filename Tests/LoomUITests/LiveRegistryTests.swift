#if DEBUG
import Foundation
import XCTest
import LoomCore
import LoomTools
import LoomUI

final class LiveRegistryTests: XCTestCase {
    private var root: URL!
    private var directory: URL!
    private var bundled: URL!
    private let compilers = (LoomCompilation.compile, LoomCompilation.compileWithModules)
    private var registry: LoomLiveRegistry?
    private var subscriptions: [LoomLiveRevisions.Subscription] = []

    private final class Publishes {
        private let lock = NSLock()
        private var count = 0
        var onPublish: (() -> Void)?

        func record() {
            lock.lock()
            count += 1
            lock.unlock()
            onPublish?()
        }

        var total: Int {
            lock.lock()
            defer { lock.unlock() }
            return count
        }
    }

    override func setUp() {
        super.setUp()
        let base = FileManager.default.temporaryDirectory.appendingPathComponent("loom-live-registry-\(UUID().uuidString)")
        root = base
        directory = base.appendingPathComponent("packages/Demo/Sources/Demo/Loom")
        bundled = base.appendingPathComponent("bundle/Loom")
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try? FileManager.default.createDirectory(at: bundled, withIntermediateDirectories: true)
        LoomCompilation.useInProcessCompiler()
    }

    override func tearDown() {
        subscriptions.removeAll()
        registry = nil
        (LoomCompilation.compile, LoomCompilation.compileWithModules) = compilers
        try? FileManager.default.removeItem(at: root)
        super.tearDown()
    }

    private func write(_ text: String, _ name: String, in folder: URL? = nil) throws {
        try Data(text.utf8).write(to: (folder ?? directory).appendingPathComponent(name))
    }

    private func watch(_ id: String) -> (LoomLiveRegistry, Publishes) {
        let registry = LoomLiveRegistry(root: root, prelude: "", libraries: .standard, tooling: LoomHostTooling(sourceDirectories: ["packages"]))
        self.registry = registry
        let publishes = Publishes()
        subscriptions.append(registry.revisions.subscribe(id: id) { publishes.record() })
        return (registry, publishes)
    }

    private func start(_ id: String, source: String) throws -> (LoomLiveRegistry, Publishes) {
        try write(source, "\(id).loom")
        try write("Text(\"bundled\")", "\(id).loom", in: bundled)
        let (registry, publishes) = watch(id)
        next(publishes) { registry.register(id: id, bundledSource: bundled.appendingPathComponent("\(id).loom")) }
        XCTAssertEqual(registry.compilations(of: id), 1)
        return (registry, publishes)
    }

    private func settle(_ publishes: Publishes, seconds: TimeInterval = 0.8) {
        let quiet = expectation(description: "no further publish")
        quiet.isInverted = true
        publishes.onPublish = { quiet.fulfill() }
        wait(for: [quiet], timeout: seconds)
        publishes.onPublish = nil
    }

    private func next(_ publishes: Publishes, _ change: () throws -> Void) rethrows {
        let published = expectation(description: "publish")
        publishes.onPublish = { published.fulfill() }
        try change()
        wait(for: [published], timeout: 10)
        publishes.onPublish = nil
    }

    private func document(_ registry: LoomLiveRegistry, _ id: String) -> Document? {
        registry.revisions.snapshot(for: id)?.document
    }

    private func expected(_ registry: LoomLiveRegistry, _ source: String, _ id: String) throws -> Document {
        let file = try XCTUnwrap(registry.sourceURL(for: id))
        let compiled = try LoomCompilation.document(source, prelude: "", libraries: .standard, trust: .app,
                                                    modules: LoomModules.fileResolver(root: file.deletingLastPathComponent()), sourceID: file.path)
        return try Document(data: compiled.encoded(), limits: .bundled)
    }

    private func checkoutPath(_ registry: LoomLiveRegistry, _ relative: String) -> String {
        registry.root.appendingPathComponent(relative).path
    }

    func testIdenticalBytesAreNotPublishedAgain() {
        let revisions = LoomLiveRevisions()
        var notified = 0
        let changed = expectation(description: "notify")
        let subscription = revisions.subscribe(id: "screen") {
            notified += 1
            changed.fulfill()
        }
        XCTAssertTrue(revisions.publish(id: "screen", compiled: Data([1, 2, 3])))
        let revision = revisions.snapshot(for: "screen")?.revision
        XCTAssertFalse(revisions.publish(id: "screen", compiled: Data([1, 2, 3])))
        XCTAssertEqual(revisions.snapshot(for: "screen")?.revision, revision)
        wait(for: [changed], timeout: 3)
        let more = expectation(description: "no second notify")
        more.isInverted = true
        DispatchQueue.main.async { if notified > 1 { more.fulfill() } }
        wait(for: [more], timeout: 0.3)
        XCTAssertEqual(notified, 1)
        XCTAssertTrue(revisions.publish(id: "screen", compiled: Data([1, 2, 4])))
        XCTAssertNotEqual(revisions.snapshot(for: "screen")?.revision, revision)
        withExtendedLifetime(subscription) {}
    }

    func testUnchangedSourceIsNotRecompiledOrPublished() throws {
        let (registry, publishes) = try start("screen", source: "Text(\"checkout\")")
        try write("Text(\"checkout\")", "screen.loom")
        registry.deliver([checkoutPath(registry, "packages/Demo/Sources/Demo/Loom/screen.loom")], rescan: false)
        registry.deliver([], rescan: true)
        settle(publishes)
        XCTAssertEqual(publishes.total, 1)
        XCTAssertEqual(registry.compilations(of: "screen"), 1)
    }

    func testRealChangePublishesOnce() throws {
        let (registry, publishes) = try start("screen", source: "Text(\"checkout\")")
        try next(publishes) { try write("Text(\"changed\")", "screen.loom") }
        settle(publishes)
        XCTAssertEqual(publishes.total, 2)
        XCTAssertEqual(registry.compilations(of: "screen"), 2)
        XCTAssertEqual(document(registry, "screen"), try expected(registry, "Text(\"changed\")", "screen"))
    }

    func testBurstOfEventsRecompilesOnce() throws {
        let (registry, publishes) = try start("screen", source: "Text(\"checkout\")")
        let file = checkoutPath(registry, "packages/Demo/Sources/Demo/Loom/screen.loom")
        try next(publishes) {
            for step in 0..<10 {
                try write("Text(\"step \(step)\")", "screen.loom")
                registry.deliver([file], rescan: false)
                Thread.sleep(forTimeInterval: 0.03)
            }
        }
        settle(publishes)
        XCTAssertEqual(publishes.total, 2)
        XCTAssertEqual(registry.compilations(of: "screen"), 2)
        XCTAssertEqual(document(registry, "screen"), try expected(registry, "Text(\"step 9\")", "screen"))
    }

    func testDependentsRecompileOnlyWhenAnImportedModuleChanges() throws {
        try write("let label = \"one\"", "parts.loom")
        let source = """
        import parts from "./parts.loom"
        Text(parts.label)
        """
        let (registry, publishes) = try start("screen", source: source)
        try write("let label = \"one\"", "parts.loom")
        try write("Text(\"unrelated\")", "other.loom")
        settle(publishes)
        XCTAssertEqual(publishes.total, 1)
        XCTAssertEqual(registry.compilations(of: "screen"), 1)

        try next(publishes) { try write("let label = \"two\"", "parts.loom") }
        settle(publishes)
        XCTAssertEqual(publishes.total, 2)
        XCTAssertEqual(registry.compilations(of: "screen"), 2)
        XCTAssertEqual(document(registry, "screen"), try expected(registry, source, "screen"))
    }

    func testADocumentWhoseModulesMatchTheBundleIsLeftAloneUntilOneChanges() throws {
        let source = "import parts from \"./parts.loom\"\nText(parts.label)", parts = "import \"./words.loom\"\nlet label = word"
        for folder in [nil, bundled] {
            for (name, text) in [("screen", source), ("parts", parts), ("words", "let word = \"one\"")] {
                try write(text, "\(name).loom", in: folder)
            }
        }
        let (registry, publishes) = watch("screen")
        registry.register(id: "screen", bundledSource: bundled.appendingPathComponent("screen.loom"))
        settle(publishes)
        XCTAssertEqual(registry.compilations(of: "screen"), 0)
        XCTAssertNil(document(registry, "screen"))

        try next(publishes) { try write("let word = \"two\"", "words.loom") }
        XCTAssertEqual(document(registry, "screen"), try expected(registry, source, "screen"))
        try next(publishes) { try write("let word = \"one\"", "words.loom") }
        XCTAssertNil(document(registry, "screen"))
        XCTAssertEqual(registry.compilations(of: "screen"), 1)
    }

    func testFailedCompileRetriesWhenAMissingModuleAppears() throws {
        let source = """
        import parts from "./parts.loom"
        Text(parts.label)
        """
        try write(source, "screen.loom")
        try write("Text(\"bundled\")", "screen.loom", in: bundled)
        let (registry, publishes) = watch("screen")
        registry.register(id: "screen", bundledSource: bundled.appendingPathComponent("screen.loom"))
        settle(publishes, seconds: 1)
        XCTAssertEqual(publishes.total, 0)
        XCTAssertGreaterThanOrEqual(registry.compilations(of: "screen"), 1)

        try next(publishes) { try write("let label = \"late\"", "parts.loom") }
        XCTAssertEqual(document(registry, "screen"), try expected(registry, source, "screen"))
        let compiled = registry.compilations(of: "screen")
        try write("let label = \"late\"", "parts.loom")
        settle(publishes)
        XCTAssertEqual(publishes.total, 1)
        XCTAssertEqual(registry.compilations(of: "screen"), compiled)
    }

    func testAPreludeFamilyEditReloadsThePreludeAndIsNoScreen() throws {
        let resources = "packages/Host/Sources/Host/Resources"
        let families = root.appendingPathComponent(resources + "/families")
        try FileManager.default.createDirectory(at: families, withIntermediateDirectories: true)
        let core = root.appendingPathComponent(resources + "/prelude.loom")
        let chat = families.appendingPathComponent("chat.loom")
        try Data("component Core() { Text(\"core\") }".utf8).write(to: core)
        try Data("component Chip() { Text(\"one\").id(\"chip\") }".utf8).write(to: chat)
        let read: () -> String? = {
            guard let text = try? String(contentsOf: core, encoding: .utf8), let family = try? String(contentsOf: chat, encoding: .utf8) else { return nil }
            return LoomPreludeBundle(core: text, families: [.init(name: "chat", text: family)]).text
        }
        try write("Chip()", "screen.loom")
        try write("Text(\"bundled\")", "screen.loom", in: bundled)
        let registry = LoomLiveRegistry(root: root, prelude: read() ?? "", preludePath: resources + "/prelude.loom", preludeFamiliesPath: resources + "/families",
                                        libraries: .standard, readPrelude: read, tooling: LoomHostTooling(sourceDirectories: ["packages"]))
        self.registry = registry
        let publishes = Publishes()
        subscriptions.append(registry.revisions.subscribe(id: "screen") { publishes.record() })
        try next(publishes) { registry.register(id: "screen", bundledSource: bundled.appendingPathComponent("screen.loom")) }
        try next(publishes) { try Data("component Chip() { Text(\"two\").id(\"chip\") }".utf8).write(to: chat) }
        XCTAssertTrue(registry.prelude.contains("Text(\"two\")"))
        XCTAssertEqual(registry.compilations(of: "screen"), 2)
        XCTAssertNil(registry.sourceURL(for: "chat"))
        XCTAssertNil(registry.sourceURL(for: "prelude"))
    }

    func testSharedInputsAreHeardOnlyWhenTheyChange() throws {
        let folder = root.appendingPathComponent("packages/Host/ru.lproj")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let read = { (name: String) in try? String(contentsOf: folder.appendingPathComponent(name), encoding: .utf8) }
        let shared = "packages/Host/ru.lproj/"
        let registry = LoomLiveRegistry(root: root, prelude: "", preludePath: shared + "prelude.loom", libraries: .standard, readPrelude: { read("prelude.loom") },
                                        librariesPath: shared + "libraries.json", readLibraries: {
            let added = LoomLibraries()
            if let name = read("libraries.json") { added.declare(LoomLibrary(name: name, summary: "", functions: [])) }
            return LoomLibraries.standard.merged(with: added)
        }, readStrings: { read("Localizable.strings").map { ["ru": ["word": $0]] } }, tooling: LoomHostTooling(sourceDirectories: ["packages"]), debounce: 0.01)
        self.registry = registry
        XCTAssertEqual(registry.compilations(of: "screen"), 0)
        var heard: [String] = []
        subscriptions = [(".appearance", "strings"), (".libraries", "libraries"), (".prelude", "prelude")].map { id, name in
            registry.revisions.subscribe(id: id) { heard.append(name) }
        }
        func save(_ name: String, _ text: String, tells id: String?) throws {
            heard = []
            try write(text, name, in: folder)
            registry.deliver([checkoutPath(registry, shared + name)], rescan: false)
            let end = Date().addingTimeInterval(id == nil ? 0.4 : 10)
            while heard.isEmpty, Date() < end { RunLoop.current.run(until: Date().addingTimeInterval(0.01)) }
            XCTAssertEqual(heard, id.map { [$0] } ?? [], "\(name) \(text)")
        }
        for (name, id) in [("Localizable.strings", "strings"), ("libraries.json", "libraries"), ("prelude.loom", "prelude")] {
            try save(name, "one", tells: id)
            try save(name, "one", tells: nil)
            try save(name, "two", tells: id)
        }
        XCTAssertEqual(registry.localized("word", language: "ru"), "two")
        XCTAssertTrue(registry.declarationsChanged)
    }

    func testAHostModuleRegisteredLaterReachesTheScreen() throws {
        let (registry, publishes) = try start("screen", source: "Text(\"one\")")
        LoomHostModules.register("late:kit", text: "let word = \"late\"")
        let source = "import \"late:kit\"\nText(word)"
        try next(publishes) { try write(source, "screen.loom") }
        XCTAssertEqual(document(registry, "screen"), try expected(registry, "Text(\"late\")", "screen"))
    }

    func testBuildProductsAreIgnored() throws {
        let (registry, publishes) = try start("screen", source: "Text(\"checkout\")")
        let build = root.appendingPathComponent("packages/Demo/.build/debug/Demo_Demo.bundle/Loom")
        try FileManager.default.createDirectory(at: build, withIntermediateDirectories: true)
        try write("Text(\"copy\")", "screen.loom", in: build)
        registry.deliver([checkoutPath(registry, "packages/Demo/.build/debug/Demo_Demo.bundle/Loom/screen.loom")], rescan: false)
        settle(publishes)
        XCTAssertEqual(publishes.total, 1)
        XCTAssertEqual(registry.compilations(of: "screen"), 1)
    }
}
#endif

