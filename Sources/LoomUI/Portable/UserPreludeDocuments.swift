import Foundation
import LoomCore

extension LoomUserPrelude {
    struct Verdict {
        weak var bundled: AnyObject?
        let trust: LoomTrust
        let states: Int
        let refusesSensitive: Bool
        let checksSkin: Bool
        let problem: String?

        func matches(_ bundled: Document, trust: LoomTrust, refusesSensitive: Bool, checksSkin: Bool) -> Bool {
            self.bundled === bundled.identityToken && states == bundled.state.count && self.trust == trust &&
                self.refusesSensitive == refusesSensitive && self.checksSkin == checksSkin
        }
    }

    final class Resolved {
        let key: String
        let document: Document
        var verdict: Verdict?

        init(key: String, document: Document) {
            self.key = key
            self.document = document
        }
    }

    struct Scan {
        weak var document: AnyObject?
    }
}
