import Foundation
import LoomCore

extension Screen {
    public func segmentFrames(of e: Element) -> [CGRect] {
        if drawsRustPage { return hostedPage?.segmentFrames(of: e) ?? [] }
        return []
    }

    public func scrollsTitles(_ e: Element) -> Bool {
        guard e.kind == .segments else { return false }
        if drawsRustPage { return hostedPage?.scrollsTitles(e) == true }
        return false
    }
}
