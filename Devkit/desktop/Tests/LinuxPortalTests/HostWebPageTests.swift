import Foundation
import PlatformLinux
import PlatformServices
import XCTest
@testable import LinuxPortal

final class HostWebPageTests: XCTestCase {
    class Pane: HostWebPane {
        var removed = false
        weak var page: HostWebPage?
        var onWithdraw: () -> Void = {}
        var offeredCallbacks: [(Int?) -> Void] = []
        var activeCallback: ((Int?) -> Void)?
        var frame = CGRect.zero, isHidden = false, alphaValue: CGFloat = 1
        var bounds: CGRect { frame }
        var exposedBounds: CGRect { frame }
        let isConcealed = false, isFlipped = true, hostWindow: PlatformWindow? = nil, parentHost: PlatformHost? = nil, subhosts: [PlatformHost] = []
        let pasteTitle = "Insert"
        var isDark = false
        func offer(_ options: [HostWebOption], over area: CGRect?, chosen: @escaping (Int?) -> Void) {
            offeredCallbacks.append(chosen)
            activeCallback = chosen
        }
        func withdrawOptions() {
            onWithdraw()
            let closing = activeCallback
            activeCallback = nil
            closing?(nil)
        }
        func pageOffersKey(_ name: String, modifiers: UInt32) -> Bool { false }
        func isWithin(_ ancestor: PlatformHost) -> Bool { false }
        func point(_ point: CGPoint, toHost target: PlatformHost?) -> CGPoint { point }
        func point(_ point: CGPoint, fromHost source: PlatformHost?) -> CGPoint { point }
        func rect(_ rect: CGRect, toHost target: PlatformHost?) -> CGRect { rect }
        func rect(_ rect: CGRect, fromHost source: PlatformHost?) -> CGRect { rect }
        func attachSlot(_ slot: PlatformHost, below sibling: PlatformHost?) {}
        func removeFromSuperview() { removed = true }
        func deliver(_ event: PlatformInputEvent) {}
        func observeLayout(_ changed: @escaping () -> Void) -> PlatformObservation { PlatformBlockObservation {} }
    }

    final class Client: LinuxWebPageClient {
        var onCrashed: () -> Void = {}
        var crashCount = 0
        var stages: [LinuxWebStage] = []
        var progress: [Double] = []
        var decide: ((Bool) -> Void)?

        func receive(_ event: LinuxWebEvent) {
            switch event {
            case .crashed:
                crashCount += 1
                onCrashed()
            case let .load(stage):
                stages.append(stage)
            case let .progress(value):
                progress.append(value)
            case let .navigation(_, reply):
                decide = reply
            default:
                break
            }
        }
    }

    private let pane = Pane()
    private let client = Client()

    private static let folder = FileManager.default.temporaryDirectory.appendingPathComponent("loom-host-webpage-\(UUID().uuidString)")
    private static let logURL = folder.appendingPathComponent("commands.jsonl")
    private static let helperURL = folder.appendingPathComponent("helper.py")
    private static var helperStarted = false
    private static var savedWake: (() -> Void)?

    private static func drainMainQueue() {
        if Thread.isMainThread {
            _ = RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01))
        } else {
            DispatchQueue.main.sync {}
        }
    }

    override class func tearDown() {
        stopCommandLogger()
        drainMainQueue()
        if let wake = savedWake {
            HostMainQueue.wake = wake
            savedWake = nil
        }
        try? FileManager.default.removeItem(at: folder)
        super.tearDown()
    }

    private static func stopCommandLogger() {
        guard helperStarted else { return }
        helperStarted = false
        HostWebEngine.shared.send("quit")
        let deadline = Date(timeIntervalSinceNow: 5)
        while HostWebEngine.shared.send("still"), Date() < deadline { Thread.sleep(forTimeInterval: 0.01) }
        XCTAssertFalse(HostWebEngine.shared.send("still"))
    }

    private func startCommandLogger() throws {
        if Self.helperStarted { return }
        try XCTSkipIf(HostWebEngine.shared.send("still"), "HostWebEngine is already running with another helper")
        if Self.savedWake == nil {
            Self.savedWake = HostMainQueue.wake
            HostMainQueue.wake = {}
        }
        try FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true)
        FileManager.default.createFile(atPath: Self.logURL.path, contents: nil)
        let script = """
        #!/usr/bin/env python3
        import json, os, socket, struct

        log_path = os.path.join(os.path.dirname(__file__), '\(Self.logURL.lastPathComponent)')
        sock = socket.fromfd(0, socket.AF_UNIX, socket.SOCK_STREAM)
        ready = b'{"event":"ready"}'
        sock.sendall(struct.pack('<IB', len(ready), 1) + ready)

        stream = sock.makefile('rb')
        while True:
            head = stream.read(4)
            if len(head) != 4:
                break
            length = struct.unpack('<I', head)[0]
            body = stream.read(length)
            if len(body) != length:
                break
            if os.path.exists(log_path):
                with open(log_path, 'ab') as out:
                    out.write(body + b'\\n')
            command = json.loads(body.decode('utf-8'))
            for event in command.get('said', []):
                text = json.dumps(event).encode()
                sock.sendall(struct.pack('<IB', len(text), 1) + text)
            if command['do'] == 'quit':
                break
        """
        try Data(script.utf8).write(to: Self.helperURL)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: Self.helperURL.path)
        Self.helperStarted = HostWebEngine.shared.start(Self.helperURL.path)
        if !Self.helperStarted, let wake = Self.savedWake {
            HostMainQueue.wake = wake
            Self.savedWake = nil
        }
        XCTAssertTrue(Self.helperStarted)
    }

    private func loggedPage(pane: Pane?, client: Client) throws -> HostWebPage {
        try startCommandLogger()
        let page = HostWebPage([:], pane: pane, client: client)
        addTeardownBlock { page.close() }
        return page
    }

    private func commands(for pageID: UInt32) -> [[String: Any]] {
        guard let data = try? Data(contentsOf: Self.logURL), let text = String(data: data, encoding: .utf8) else { return [] }
        return text.split(separator: "\n").compactMap { line in
            guard let object = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any], object["page"] as? Int == Int(pageID) else { return nil }
            return object
        }
    }

    private func waitForCommands(pageID: UInt32, count: Int, file: StaticString = #filePath, line: UInt = #line) throws -> [[String: Any]] {
        let deadline = Date(timeIntervalSinceNow: 5)
        var received = commands(for: pageID)
        while received.count < count, Date() < deadline {
            Thread.sleep(forTimeInterval: 0.01)
            received = commands(for: pageID)
        }
        return try XCTUnwrap(received.count >= count ? received : nil, "Expected \(count) commands for page \(pageID), got \(received.count): \(received)", file: file, line: line)
    }

    private func say(_ page: HostWebPage, _ event: String, _ values: [String: Any] = [:]) {
        let probe = HostWebPage([:], pane: nil, client: Client())
        defer { probe.close() }
        page.send("say", ["said": [values.merging(["event": event, "page": Int(page.id)]) { $1 }, ["event": "cursor", "page": Int(probe.id), "shape": "text"]]])
        let deadline = Date(timeIntervalSinceNow: 5)
        while probe.cursor == 0, Date() < deadline { Self.drainMainQueue() }
        XCTAssertEqual(probe.cursor, 2, event)
    }

    private func answers(of page: UInt32, count: Int, after commands: Int) throws -> [[String: Any]] {
        let answers = try waitForCommands(pageID: page, count: commands).filter { $0["do"] as? String == "answer" }
        XCTAssertEqual(answers.count, count)
        return answers
    }

    func testCrashEndsTheFieldAndItsCallbackCanCloseThePage() throws {
        let page = try loggedPage(pane: pane, client: client)
        say(page, "field", ["field": ["x": 1, "y": 2, "height": 16, "size": 12]])
        page.compose("a")
        XCTAssertNotNil(page.field)
        var withdrawn = 0
        pane.onWithdraw = { withdrawn += 1 }
        client.onCrashed = {
            XCTAssertEqual(withdrawn, 1)
            XCTAssertNil(page.field)
            XCTAssertEqual(page.composed, "")
            page.close()
        }
        say(page, "crashed")
        XCTAssertEqual(client.crashCount, 1)
        XCTAssertEqual(page.id, 0)
        XCTAssertNil(pane.page)
    }

    func testFailedAnswerCanCloseThePage() throws {
        let page = try loggedPage(pane: pane, client: client)
        var failures = 0
        page.call("pending", arguments: [:], isolated: false) { _ in
            failures += 1
            page.close()
        }
        say(page, "crashed")
        XCTAssertEqual(failures, 1)
        XCTAssertEqual(page.id, 0)
        XCTAssertNil(pane.page)
    }

    func testCloseDoesNotRetainAReentrantPendingAnswer() throws {
        try startCommandLogger()
        var page: HostWebPage? = HostWebPage([:], pane: nil, client: Client())
        weak var weakPage = page

        page?.call("pending", arguments: [:], isolated: false) { _ in
            guard let current = page else { return }
            current.call("nested", arguments: [:], isolated: false) { _ in current.close() }
        }
        page?.close()
        page = nil

        XCTAssertNil(weakPage)
    }

    func testReentrantCloseDuringWithdrawDoesNotOfferNewMenu() throws {
        let page = try loggedPage(pane: pane, client: Client())
        say(page, "options", ["entries": [["title": "Old"]]])
        pane.onWithdraw = { [weak pane] in
            pane?.onWithdraw = {}
            page.close()
        }
        page.send("say", ["said": [["event": "options", "page": Int(page.id), "entries": [["title": "New"]]]]])
        let deadline = Date(timeIntervalSinceNow: 5)
        while page.id != 0, Date() < deadline { Self.drainMainQueue() }
        XCTAssertEqual(page.id, 0)
        XCTAssertEqual(pane.offeredCallbacks.count, 1)
    }

    func testAnOptionCannotOutliveThePaneOwner() throws {
        let page = try loggedPage(pane: pane, client: Client())
        say(page, "paste", ["question": 1])
        let choose = try XCTUnwrap(pane.activeCallback)
        let replacement = try loggedPage(pane: pane, client: Client())
        choose(0)
        XCTAssertEqual(try answers(of: page.id, count: 1, after: 3).first?["value"] as? Bool, false)
        XCTAssertTrue(pane.page === replacement)
    }

    func testAnOldPageCloseDoesNotClearAReopenedPageOwner() throws {
        let oldPage = try loggedPage(pane: pane, client: Client())
        let newPage = try loggedPage(pane: pane, client: Client())

        oldPage.close()

        XCTAssertTrue(pane.page === newPage)
        say(newPage, "paste", ["question": 12])
        XCTAssertNotNil(pane.activeCallback)
    }

    func testAnOldPageDoesNotNotifyItsClientAfterPaneHandoff() throws {
        let newClient = Client()
        let oldPage = try loggedPage(pane: pane, client: client)
        let newPage = try loggedPage(pane: pane, client: newClient)
        say(oldPage, "finished")
        say(newPage, "finished")
        newPage.close()
        say(oldPage, "finished")
        say(oldPage, "confirm", ["question": 13])
        let answer = try answers(of: oldPage.id, count: 1, after: 5).first
        XCTAssertEqual(answer?["question"] as? Int, 13)
        XCTAssertEqual(answer?["value"] as? Bool, false)
        XCTAssertTrue(client.stages.isEmpty)
        XCTAssertEqual(newClient.stages, [.finished])
    }

    func testNavigationClearsFieldAndComposition() throws {
        let page = try loggedPage(pane: nil, client: client)
        let url = try XCTUnwrap(URL(string: "https://example.com"))
        say(page, "history", ["back": [1]])
        let item = try XCTUnwrap(page.history.back.first)
        let actions: [() -> Void] = [{ page.load(url, prefersCache: false) }, page.reload, { page.go(to: item) }]
        for navigate in actions {
            say(page, "field", ["field": ["x": 1, "y": 2, "height": 16, "size": 12]])
            page.compose("before navigation")
            XCTAssertNotNil(page.field)
            navigate()
            XCTAssertNil(page.field)
            XCTAssertEqual(page.composed, "")
        }
    }

    func testOpenWithoutAHelperReturnsNilAndCleansPane() {
        let savedPane = HostWebViews.makePane
        defer { HostWebViews.makePane = savedPane }
        HostWebViews.makePane = { [pane] in
            Self.stopCommandLogger()
            return pane
        }
        XCTAssertNoThrow(try startCommandLogger())
        XCTAssertNil(HostWebViews(helper: Self.helperURL.path, folder: "").open(PlatformWebViewSetup(messageName: "app", store: .ephemeral), client: client))
        XCTAssertNil(pane.page)
        XCTAssertTrue(pane.removed)
        XCTAssertEqual(client.crashCount, 0)
    }
}
