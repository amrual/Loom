import Foundation
import LoomCore

struct LoomRecital {
    let nonce = UInt64.random(in: .min ... .max)
    var secrets: [UInt32: String] = [:]
    var listed: [Value] { secrets.isEmpty ? [] : [.string(String(nonce))] + secrets.keys.map { .int(Int($0)) } }

    func said(_ text: String) -> String {
        secrets.isEmpty ? text : LoomSpokenContent.recite(text, nonce, secrets)
    }
}

struct LoomAccessibilityInfo: Equatable {
    var role: LoomAccessibilityRole, label: String, value: LoomAccessibilityValue? = nil, help: String? = nil, enabled: Bool
}
