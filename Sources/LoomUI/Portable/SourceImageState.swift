import Foundation
import LoomCore

struct LoomSourceImageKey: Hashable {
    let name: String
    let width: CGFloat
    let height: CGFloat
    let scale: CGFloat
    let options: LoomImageOptions?
    var tint: UInt64? = nil
    var gray = false
    var greyTint = false

    var hasBakedBlur: Bool { (options?.blur ?? 0) > 0 }
}

package struct LoomSourceImageState<Image: AnyObject> {
    struct Change {
        fileprivate let key: LoomSourceImageKey
        fileprivate let firstName: String?
        fileprivate let fade: Double
        fileprivate let resamples: Bool
        let clearsWhilePending: Bool
    }

    package enum Arrival: Equatable {
        case held
        case cleared
        case shown(fade: Double?)
    }

    struct Held {
        let image: Image?
    }

    static var arrivalFade: Double { 0.2 }

    var key: LoomSourceImageKey?
    private(set) var swapFade = 0.0
    private var firstName: String?
    private var held: Held?
    private var resamples = false

    package init() {}

    func change(to next: LoomSourceImageKey, hasPicture: Bool, sameContent: Bool, crossfade: Double?) -> Change {
        let blurs = next.hasBakedBlur && key?.hasBakedBlur != true
        let resamples = sameContent && !blurs && key?.scale != next.scale
        let sameShade = key.map { $0.gray == next.gray && $0.greyTint == next.greyTint } ?? true
        let sameInk = sameShade && key?.tint == next.tint
        let swap = LoomSourceImageChange(crossfade: resamples ? nil : crossfade, hasPicture: hasPicture && key != nil, sameContent: sameContent, sameName: key?.name == next.name, waitingFade: swapFade)
        return Change(key: next, firstName: key?.name == next.name && !blurs && sameInk ? firstName : nil, fade: swap.fade, resamples: resamples,
                      clearsWhilePending: swap.clearsWhilePending)
    }

    mutating func start(_ change: Change) {
        self = Self()
        key = change.key
        firstName = change.firstName
        swapFade = change.fade
        resamples = change.resamples
    }

    package mutating func accept(hasImage: Bool, animated: Bool) -> Bool? {
        guard hasImage || !resamples else { return nil }
        defer { resamples = false }
        return animated && !resamples
    }

    package mutating func arrive(_ image: Image?, animated: Bool, holdsFirst: Bool) -> Arrival {
        if holdsFirst, let firstName, firstName == key?.name {
            held = Held(image: image)
            return .held
        }
        guard image != nil else { return .cleared }
        firstName = key?.name
        defer { swapFade = 0 }
        if swapFade > 0 { return .shown(fade: swapFade) }
        return .shown(fade: animated ? Self.arrivalFade : nil)
    }

    mutating func letGo() -> Held? {
        defer { held = nil }
        return held
    }
}
