import CLoomHost
import Foundation
import LoomApp; import LoomCore
import LoomUI

extension LoomFrames {
    private static var pending: [UInt64: LoomImageRequest] = [:]
    private static var key = [UInt8](repeating: 0, count: 4096)
    public static func pump() {
        guard let source else { return }
        while true {
            let ask = loom_frames_ask_into(&key, key.count)
            guard ask.kind != 0 else { return }
            let name = String(decoding: key.prefix(Int(ask.key_length)), as: UTF8.self)
            switch ask.kind {
            case 1: open(name)
            case 2: frames(name, ask)
            case 4:
                let size = CGSize(width: Int(ask.width), height: Int(ask.height)), color = LoomTheme.rgb(ask.ink >> 8)
                pending[ask.image.ticket] = source.outline(name, size: size, color: color) { image in
                    defer { pending[ask.image.ticket] = nil }
                    guard let image, let bytes = LoomBitmap.packedRows(image) else { return }
                    _ = loom_frames_answer(ask, UInt32(image.width * 4), bytes, bytes.count)
                }
            case 5: pending.removeValue(forKey: ask.image.ticket)?.cancel()
            default: source.close(name)
            }
        }
    }

    private static func open(_ key: String) {
        source?.open(key) { info in
            DispatchQueue.main.async {
                let bytes = Array(key.utf8)
                loom_frames_source_opened(bytes, bytes.count, UInt32(clamping: info?.width ?? 0), UInt32(clamping: info?.height ?? 0),
                                          UInt32(clamping: info?.frames ?? 0), UInt32(clamping: info?.rate ?? 0), info?.tintable ?? false)
            }
        }
    }

    private static func frames(_ key: String, _ ask: LoomFrameAsk) {
        source?.frames(key, first: Int(ask.first), count: Int(ask.count), step: Int(ask.step), width: Int(ask.width), height: Int(ask.height)) { frames in
            DispatchQueue.main.async {
                let bytes = frames?.data ?? []
                if loom_frames_answer(ask, UInt32(clamping: frames?.rowBytes ?? 0), bytes, bytes.count) { pump() }
            }
        }
    }
}
