import Foundation
import LoomCore
import LoomGeometry

protocol LoomGlassMemberLayer: AnyObject {
    associatedtype Related
    var superlayer: Related? { get }
    var bounds: CGRect { get }
    var unpressedShift: CGPoint? { get }
    func convert(_ rect: CGRect, to layer: Related?) -> CGRect
}

enum LoomGlassMemberMove: Equatable {
    case keep
    case refresh(at: CGRect)
    case move

    static func next(to frame: CGRect, placed: CGRect, refreshes: Bool) -> Self {
        if frame == placed { return refreshes ? .refresh(at: frame) : .keep }
        return .move
    }
}

enum LoomGlassMemberPress {
    static func offset(of frame: CGRect, around anchor: CGPoint, scaleX: CGFloat, scaleY: CGFloat) -> CGPoint {
        CGPoint(x: (scaleX - 1) * (frame.midX - anchor.x), y: (scaleY - 1) * (frame.midY - anchor.y))
    }

    static func restingFrame<Layer: LoomGlassMemberLayer>(of member: Layer, in group: Layer) -> CGRect where Layer.Related == Layer {
        var frame = member.bounds
        var source = member
        var current: Layer? = member
        while let layer = current, layer !== group {
            guard let parent = layer.superlayer else { break }
            if let shift = layer.unpressedShift {
                if source !== layer { frame = source.convert(frame, to: layer) }
                frame = frame.offsetBy(dx: shift.x, dy: shift.y)
                source = parent
            }
            current = parent
        }
        return source === group ? frame : source.convert(frame, to: group)
    }

    static func target(_ press: LoomTransform3D, of placed: CGRect, around anchor: CGPoint) -> LoomTransform3D {
        let shift = offset(of: placed, around: anchor, scaleX: press.m11, scaleY: press.m22)
        var target = press
        target.m41 += shift.x
        target.m42 += shift.y
        return target
    }
}
