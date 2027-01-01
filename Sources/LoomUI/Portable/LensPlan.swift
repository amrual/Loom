import Foundation

struct LoomLensPlan: Equatable {
    let frame: CGRect
    let progress: CGFloat
    let scale: CGFloat
    var canvas = CGSize.zero
    var showsSurface = false
    var closes = false
    var renderBounds = CGRect.zero
}

extension LoomLensPlan {
    init?(flags: UInt32, frame: CGRect, progress: CGFloat, scale: CGFloat, renderBounds: CGRect) {
        guard flags & 1 != 0 else { return nil }
        self.init(frame: frame, progress: progress, scale: scale, showsSurface: flags & 2 != 0, closes: flags & 4 != 0,
                  renderBounds: renderBounds)
    }
}

struct LoomLensStage {
    private(set) var state: LoomLensPlan?

    mutating func advance(to next: LoomLensPlan) -> Bool {
        guard next != state else { return false }
        state = next
        return true
    }

    mutating func reset() {
        state = nil
    }
}
