import Foundation
import LoomCore

protocol LoomMenuPointHost {
    func absoluteFrame(_ e: Element) -> CGRect
    func menuSegments(_ e: Element, at point: CGPoint) -> (x: CGFloat, slots: [CGRect])?
}

extension LoomMenuPointHost {
    func menuPointArguments(_ e: Element, at point: CGPoint) -> [Value] {
        let frame = absoluteFrame(e)
        return [.double(Double(point.x - frame.minX)), .double(Double(point.y - frame.minY)), .double(Double(point.x)), .double(Double(point.y)), .int(segmentIndex(e, at: point))]
    }
    func segmentIndex(_ e: Element, at point: CGPoint) -> Int {
        guard e.kind == .segments, let segments = menuSegments(e, at: point) else { return -1 }
        return segments.slots.firstIndex { segments.x >= $0.minX && segments.x < $0.maxX } ?? -1
    }
}
