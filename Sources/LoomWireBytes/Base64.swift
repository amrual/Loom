import CLoomBridge
import Foundation

public enum LoomBase64 {
    public static func decode(_ source: String) -> Data? {
        let count = source.utf8.count
        guard count % 4 == 0 else { return nil }
        guard count > 0 else { return Data() }
        var output = [UInt8](repeating: 0, count: count / 4 * 3 + 1)
        guard loom_wire_bytes_unpack_into(LOOM_WIRE_BYTES_BASE64_WITH_PADDING_COUNT, source, count, &output, output.count) == LOOM_BRIDGE_DONE else { return nil }
        return Data(bytes: output, count: output.count - 1 - Int(output[output.count - 1]))
    }
}
