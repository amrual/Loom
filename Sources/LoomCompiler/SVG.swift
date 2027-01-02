import Foundation
import LoomCore

public struct SVGError: Error, CustomStringConvertible {
    public let message: String
    public var description: String { "svg: \(message)" }
}

public enum LoomSVG {
    public static func compile(_ source: String, limits: VectorLimits = .app) throws -> (vector: LoomVector, warnings: [String]) {
        let numbers = [limits.maxNodes, limits.maxPoints, limits.maxStops, limits.maxDepth, limits.maxGradients, limits.maxClips, limits.maxDash, limits.maxSourceBytes, limits.maxUseDepth].map { String(max(0, $0)) }.joined(separator: ",")
        let unreadable = SVGError(message: "the picture could not be read")
        let bytes = LoomCompilerCall.answer(#"{"operation":"drawing","limits":[\#(numbers)]}"#, Array(source.utf8))
        var reply = LoomRustReader(bytes)
        guard let status = reply.byte(), reply.slice(8) != nil else { throw unreadable }

        func text() throws -> String {
            guard let length = reply.integer(8), let count = Int(exactly: length),
                  let block = reply.take(count) else { throw unreadable }
            return String(decoding: block, as: UTF8.self)
        }

        guard status == 0 else { throw SVGError(message: try text()) }
        let start = 1 + 8 + 8
        guard let length = reply.integer(8).flatMap(Int.init(exactly:)), reply.slice(length) != nil,
              let (vector, end) = try? LoomVector.decode(bytes, from: start, limits: limits, checked: false), end == start + length,
              let warnings = reply.integer(8) else { throw unreadable }
        return (vector, try (0 ..< warnings).map { _ in try text() })
    }

    public static func fileResolver(base: URL) -> (String) -> String? {
        { name in
            guard !name.isEmpty, name.count <= 256, !name.hasPrefix("/"),
                  !name.contains(".."), !name.contains("\\"), !name.contains(":") else { return nil }
            return try? String(contentsOf: base.appendingPathComponent(name), encoding: .utf8)
        }
    }
}
