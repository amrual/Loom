import CLoomBridge
import LoomBridge

public struct LoomKeyChord: Equatable {
    public let key: String
    public let keyCode: UInt16
    public let characters: String
    public let modifiers: LoomModifierFlags

    public init?(_ text: String) {
        guard let bytes = try? loom_cli_request(8, text, text.utf8.count).bytes() else { return nil }
        var input = LoomRustReader(bytes)
        guard let code = input.integer(2), let flags = input.integer(4),
              let character = input.count().flatMap(Unicode.Scalar.init),
              let key = input.text(), input.isAtEnd else { return nil }
        self.key = key
        keyCode = UInt16(code)
        characters = String(character)
        modifiers = LoomModifierFlags(rawValue: UInt(flags))
    }
}
