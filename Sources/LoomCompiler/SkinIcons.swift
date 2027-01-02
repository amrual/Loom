import Foundation
import LoomCore

public enum LoomSkinIcons {
    public struct Layer {
        public var id: String
        public var official: Bool
        public var icons: [String: String]

        public init(id: String, official: Bool, icons: [String: String]) {
            self.id = id
            self.official = official
            self.icons = icons
        }
    }

    public struct Result {
        public var table: [UInt8]?
        public var names: [String]
        public var failures: [String: String]
    }

    public struct Failure: Error, CustomStringConvertible {
        public let description: String

        public init(_ description: String) {
            self.description = description
        }
    }

    public struct Limits: Equatable {
        public let count: Int
    }

    public static let imported = Limits(count: 64)

    public static func compile(_ layers: [Layer]) throws -> Result {
        let packet = LoomRustPacket(.list(layers.map { layer in
            .list([
                .string(layer.id),
                .bool(layer.official),
                .list(layer.icons.flatMap { [.string($0.key), .string($0.value)] })
            ])
        }))
        var reply = LoomRustReader(LoomCompilerCall.answer(#"{"operation":"skinIcons"}"#, packet.bytes))
        guard let status = reply.byte() else { throw Failure("Could not compile skin icons.") }
        guard status == 0 else { throw Failure(reply.text() ?? "Could not compile skin icons.") }
        guard let hasTable = reply.byte() else { throw Failure("Could not compile skin icons.") }
        let table: [UInt8]?
        if hasTable != 0 {
            guard let length = reply.count(), let bytes = reply.take(length) else {
                throw Failure("Could not compile skin icons.")
            }
            table = bytes
        } else {
            table = nil
        }
        guard let names = reply.items(minimum: 4, { $0.text() }),
              let pairs = reply.items(minimum: 8, { reader -> (String, String)? in
                  guard let key = reader.text(), let value = reader.text() else { return nil }
                  return (key, value)
              }) else {
            throw Failure("Could not compile skin icons.")
        }
        return Result(table: table, names: names, failures: Dictionary(uniqueKeysWithValues: pairs))
    }

    public static func vector(_ source: String) throws -> LoomVector {
        let bytes = LoomCompilerCall.answer(#"{"operation":"skinIconVector"}"#, Array(source.utf8))
        var reply = LoomRustReader(bytes)
        guard let status = reply.byte() else { throw Failure("Could not compile icon.") }
        guard status == 0 else { throw Failure(reply.text() ?? "Could not compile icon.") }
        let start = 5
        guard let length = reply.count(), reply.slice(length) != nil,
              let (vector, end) = try? LoomVector.decode(bytes, from: start, limits: .skinIcon, checked: false),
              end == start + length else {
            throw Failure("Could not compile icon.")
        }
        return vector
    }
}
