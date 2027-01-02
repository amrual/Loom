@testable import LoomDesktop
@testable import LoomRenderer
import Foundation
import LoomCompiler
import LoomCore
import LoomTools
import XCTest

final class HiddenFieldRecordTests: DesktopTextTestCase {
    private let kinds = [
        ("bound", ".secure(hidden)", ", text: $word"),
        ("own", ".secure(hidden)", ""),
        ("named", ".secretField(hidden ? \"key\" : \"\").secure(hidden)", ""),
    ]
    private let reports = [("silent", ""), ("copying", ".onChange { told = newValue }"), ("telling", ".onChange { emit(\"changed\", newValue) }.onTap { emit(\"sent\") }")]

    private func finds(_ told: String) -> Bool { told.contains("riv") || told.contains("qu") }

    private func whatIsPrinted(_ body: () throws -> Void) throws -> String {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let stream = try XCTUnwrap(fopen(file.path, "w"))
        defer { try? FileManager.default.removeItem(at: file) }
        fflush(nil)
        let kept = [dup(1), dup(2)]
        dup2(fileno(stream), 1)
        dup2(fileno(stream), 2)
        defer { fclose(stream) }
        do {
            defer {
                fflush(nil)
                for (at, old) in kept.enumerated() { dup2(old, Int32(at + 1)); close(old) }
            }
            try body()
        }
        return try String(contentsOf: file, encoding: .utf8)
    }

    func testNothingRecordsTheTextOfAHiddenField() throws {
        for (kind, modifiers, binding) in kinds {
            for (report, handlers) in reports {
                for way in ["click", "app"] {
                    let name = "\(kind) \(report) \(way)"
                    let journal = LoomDiagnostics()
                    var hidden = false, entries: [String] = [], rows: [String] = [], frames: [String] = [], printed = ""
                    journal.onEntry = { entry in
                        guard hidden else { return }
                        entries.append("\(entry.kind) \(entry.name) \(entry.arguments ?? []) \(String(describing: entry.value)) \(String(describing: entry.previous))")
                    }
                    let screen = try journal.withRecording {
                        try open("state hidden = false\nstate word = \"\"\nstate told = \"\"\nVStack { TextField(\"Input\"\(binding))\(modifiers)\(handlers).id(\"field\").fillWidth() }")
                    }
                    let e = try element(screen, "field")
                    func draw() { for _ in 0..<2 { screen.frame(size, scale: 1, time: 0) } }
                    func act() throws {
                        draw()
                        for letter in "river" { screen.type(String(letter)) }
                        draw()
                        printed = try whatIsPrinted {
                            screen.runtime.set("hidden", .bool(true))
                            draw()
                            hidden = true
                            let trace = try? LoomRecordingTrace<Int>(document: screen.runtime.document, seconds: 30, live: false)
                            try? trace?.attach(to: screen.runtime)
                            func look() throws {
                                draw()
                                rows.append(String(decoding: try screen.elementTree(), as: UTF8.self))
                                if let trace, trace.isAttached(to: screen.runtime) {
                                    trace.capture(size: size, slots: screen.runtime.slots, scroll: nil, scrollKey: nil, rows: screen.elementInspector().inspectionOfEverything())
                                }
                            }
                            try look()
                            for letter in "quartz" { screen.type(String(letter)); try look() }
                            for key in ["backspace", "return"] { screen.key(key, modifiers: 0); try look() }
                            screen.key("a", modifiers: 16)
                            screen.key("backspace", modifiers: 0)
                            try look()
                            screen.key("z", modifiers: 18)
                            try look()
                            frames = trace?.frames.map { "\($0.slots) \($0.events)" } ?? []
                            trace?.detach()
                        }
                    }
                    if way == "click" {
                        try pressLed(screen, [screen.window(e).apply(CGPoint(x: 30, y: e.frame.height / 2))], size) { do { try act() } catch { XCTFail("\(error)") } }
                    } else {
                        XCTAssertTrue(screen.focus(on: "field"))
                        try act()
                    }
                    XCTAssertFalse(rows.isEmpty, name)
                    if report == "telling" { XCTAssertFalse(entries.isEmpty, name) }
                    for (place, told) in [("journal", entries), ("recording", frames), ("tree", rows), ("output", [printed])] {
                        XCTAssertEqual(told.filter(finds).count, 0, "\(name): \(place), \(told.count) looked at \(place == "journal" ? Set(told.filter(finds).map { $0.split(separator: " ").prefix(2).joined(separator: " ") }).sorted() : [])")
                    }
                    XCTAssertFalse(finds(screen.runtime.lastActionError ?? ""), name)
                }
            }
        }
    }

    func testARecordingEndsWhenAFieldHidesItsText() throws {
        for (kind, modifiers, _) in kinds where kind != "bound" {
            let screen = try open("state hidden = false\nstate told = \"\"\nVStack { TextField(\"Input\")\(modifiers).onChange { told = newValue }.id(\"field\").fillWidth() }")
            let trace = try LoomRecordingTrace<Int>(document: screen.runtime.document, seconds: 30, live: false)
            try trace.attach(to: screen.runtime)
            func look() { trace.capture(size: size, slots: screen.runtime.slots, scroll: nil, scrollKey: nil, rows: []) }
            look()
            XCTAssertEqual(trace.frames.count, 1, kind)
            screen.runtime.set("hidden", .bool(true))
            screen.frame(size, scale: 1, time: 0)
            look()
            XCTAssertTrue(trace.frames.isEmpty, kind)
            XCTAssertFalse(trace.isAttached(to: screen.runtime), kind)
        }
    }
}
