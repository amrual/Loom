import CLoomBridge
import Foundation
import LoomGeometry
import XCTest
@testable import LoomCompiler
@testable import LoomCore

class ZeroMeasurer: TextMeasurer {
    func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { .zero }
    func imageSize(_ element: Element) -> CGSize { .zero }
}

func referenceFormatter(_ locale: String, _ zone: TimeZone?, date: DateFormatter.Style = .none, time: DateFormatter.Style = .none) -> DateFormatter {
    let formatter = DateFormatter()
    (formatter.locale, formatter.timeZone, formatter.dateStyle, formatter.timeStyle) = (Locale(identifier: locale), zone, date, time)
    formatter.dateFormat = LoomFormatters.spaced(formatter.dateFormat)
    return formatter
}

struct SeededGenerator: RandomNumberGenerator {
    var state: UInt64
    mutating func next(_ upperBound: Int) -> Int {
        state = state &* 6364136223846793005 &+ 1442695040888963407
        return Int((state >> 33) % UInt64(upperBound))
    }

    mutating func next() -> UInt64 {
        state = state &* 6364136223846793005 &+ 1442695040888963407
        return state ^ (state >> 29)
    }
}

class FixedEnvironment: LoomEnvironment {
    var loomLocale: Locale
    var loomTimeZone: TimeZone

    init(locale: String, zone: String) {
        loomLocale = Locale(identifier: locale)
        loomTimeZone = TimeZone(identifier: zone) ?? .current
    }

    func localized(_ key: String) -> String { key }
}

private var builtins: [String: LoomValuePlan] = [:]

func builtin(_ name: String, _ arguments: [Value], _ environment: LoomEnvironment?) -> Value {
    let call = "\(name)(\(arguments.indices.map { "input[\($0)]" }.joined(separator: ", ")))"
    if builtins[call] == nil {
        let page = try? LoomCompiler.compile("state input = []\nVStack { let result = \(call); Text(str(result)) }")
        builtins[call] = page.flatMap { LoomValuePlan(document: $0, input: "input") }
    }
    guard let plan = builtins[call] else {
        XCTFail(call)
        return .null
    }
    return plan.evaluate(.list(arguments), environment: environment)
}

func encodedPage(_ state: [UInt8] = [0], vectors: [[UInt8]] = []) -> Data {
    let names: [UInt8] = [6, 0, 1, 1, 97, 1, 1, 0, 0, 1, 0], spacer: [UInt8] = [0, 0, 0, 1, 5, 0, 0, 0, 0, 0, 0, 7, 0]
    let parts: [[UInt8]] = [Document.magic, names, state, spacer, [UInt8(vectors.count)]]
    return Data((parts + vectors).joined())
}

func texts(_ e: Element) -> [String] {
    (e.kind == .text ? [e.style.text] : []) + e.children.flatMap(texts)
}

func texts(_ runtime: LoomRustSession) -> [String] { texts(runtime.root) }

func settle(_ e: Element) {
    e.dirty = []
    for c in e.children { settle(c) }
}

class Fonts: LoomEnvironment, LoomTextFontProvider {
    let loomTextStyles = ["title"]
    var family = "Georgia"
    var textFontsKey: Int? { family.hashValue }

    func localized(_ key: String) -> String { key }

    func loomTextFont(style: String, weight: String?, size: CGFloat?) -> LoomFont? {
        guard style == "title" else { return nil }
        return LoomFont.named(family, size: size ?? 17)
    }
}

func frames(_ e: Element, _ out: inout [CGRect]) {
    for c in e.layoutChildren {
        out.append(c.frame)
        frames(c, &out)
    }
}

func loomRuntime(_ source: String, state: [String: Value] = [:], libraries: LoomLibraries? = nil, trust: LoomTrust = .untrusted, maximumElements: Int = LoomRuntimeLimits.elements, encoded: Bool = false) throws -> LoomRustSession {
    let document = try LoomCompiler.compile(source, libraries: libraries)
    return LoomRustSession(document: encoded ? try Document(data: document.encoded()) : document, initialState: state, libraries: libraries, trust: trust, maximumElements: maximumElements)
}

func runtime(_ source: String) throws -> LoomRustSession { try loomRuntime(source, trust: .app, encoded: true) }

func root(_ source: String, _ state: [String: Value] = [:], trust: LoomTrust = .untrusted) throws -> Element {
    try loomRuntime(source, state: state, trust: trust).root
}

func list(_ rt: LoomRustSession) throws -> Element {
    try XCTUnwrap(rt.lazyForEaches.first)
}

extension XCTestCase {
    func awaitMain(after seconds: Double? = nil) {
        let turned = expectation(description: "main queue")
        if let seconds { DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { turned.fulfill() } } else { DispatchQueue.main.async { turned.fulfill() } }
        wait(for: [turned], timeout: 10)
    }

    func temporaryFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        return folder
    }
}

extension LoomLabelAsk {
    static func wrapped(from start: Int = 0, above: Int = 0, width: CGFloat, limit: Int = 0, truncation: UInt8 = 0, indent: CGFloat = 0) -> Self {
        var ask = Self()
        (ask.start, ask.length, ask.above, ask.width, ask.indent) = (start, -1, above, Double(width), Double(indent))
        ask.stack = LoomLabelStack(limit: limit, mode: LoomTextLineMode.standard.rawValue)
        (ask.truncation, ask.cutsOnlyWhenTextRemains, ask.keepsWidestLine) = (truncation, true, true)
        return ask
    }
}

extension LoomClusterText {
    static func measured(_ text: String, font: LoomFont, advance: (NSRange) -> CGFloat) -> LoomClusterText {
        let source = text as NSString
        var runs: [Run] = [], start = 0
        while start < source.length {
            let range = source.rangeOfComposedCharacterSequence(at: start)
            var style = LoomClusterStyle(font: font)
            if source.character(at: start) != 9 { style.attachment = advance(range) }
            runs.append(.init(source.substring(with: range), style: style))
            start = NSMaxRange(range)
        }
        return LoomClusterText(runs)
    }
}

extension LoomClusterBreaker {
    func wrapped(_ ask: LoomLabelAsk, mark: LoomClusterLine? = nil) throws -> Laid {
        try XCTUnwrap(lay(ask, rows: max(1, length), places: length + 8) { _, _ in mark })
    }

    func lastLine(at start: Int = 0, width: CGFloat, truncation: LoomTextTruncation, mark: LoomClusterLine) throws -> LoomClusterLine {
        try XCTUnwrap(wrapped(.wrapped(from: start, width: width, limit: 1, truncation: truncation.rawValue), mark: mark).lines.first)
    }
}

extension LoomHostLayout {
    @discardableResult
    func probe(_ runtime: LoomRustSession, _ element: Element, _ proposal: CGSize, at origin: CGPoint? = nil) -> CGSize {
        var paths: [ObjectIdentifier: [Value]] = [:]
        guard runtime.prepareLayout(self), let path = runtime.pagePath(to: element, &paths) else { XCTFail("Missing page element"); return .zero }
        defer { runtime.measuring = nil }
        var request: [Value] = [.string("hostElement"), .list(path), .double(proposal.width), .double(proposal.height), .bool(element.kind == .text && element.awaitsMeasure)]
        if let origin { request += [.double(origin.x), .double(origin.y)] }
        guard var reply = runtime.handle?.observe(request), let size = reply.size(), let frame = reply.rect(), let count = reply.count(), reply.isAtEnd else { XCTFail("Missing element layout"); return .zero }
        measureCount += count
        if origin != nil {
            _ = runtime.adoptFrames(runtime, placed: true)
            element.frame = frame
        } else { element.awaitsMeasure = false }
        return size
    }

    func place(_ runtime: LoomRustSession, _ element: Element, _ frame: CGRect) {
        probe(runtime, element, frame.size, at: frame.origin)
    }
}
