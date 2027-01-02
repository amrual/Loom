#if os(Linux) || os(Windows)
import CLoomHost
import LoomUI
@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

struct HostedFrames {
    struct Frame: Decodable {
        let picture: Data, offsets: [Double]?, values: [Data?]?, count: Int?, events: [String]?, film: [Data]?
        func decodedValues() throws -> [Value?] {
            try XCTUnwrap(values).map { data in
                guard let data else { return nil }
                var reader = LoomRustReader(Array(data))
                return try XCTUnwrap(reader.value())
            }
        }
        func singleValue() throws -> Value? { try XCTUnwrap(decodedValues().first) }
    }
    private static let swiftFrames = Result { () throws -> [String: [Frame]] in
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("CheckScreens/RustHostedPage.json.zst")
        let bytes = try XCTUnwrap(LoomZstandard.frames(Array(Data(contentsOf: url))[...], expected: 32972922))
        return try JSONDecoder().decode([String: [Frame]].self, from: Data(bytes))
    }
    private var frameIndex = 0
    mutating func next(_ name: String) throws -> Frame { try next(name, in: Self.swiftFrames.get()) }
    mutating func next<T>(_ name: String, in frames: [String: [T]]) throws -> T {
        defer { frameIndex += 1 }
        return try XCTUnwrap((frames["\(LoomSystem.current).\(name)"] ?? frames[name])?.dropFirst(frameIndex).first)
    }
}
#endif
