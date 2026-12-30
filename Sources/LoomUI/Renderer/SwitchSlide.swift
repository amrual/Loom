import Foundation
import LoomCore

final class SwitchSlide {
    private var link: ElementLink?
    private var turn = 0
    private var growth = Track(0.0)
    private var pull = Track(0.0)
    var lens = ThumbLens()
    private(set) var place = 0.0
    private(set) var lift = 0.0
    private(set) var offset = 0.0
    private(set) var isMoving = false

    func update(_ e: Element, on: Bool, held: Bool, offset: Double, unit: CGFloat, glass: Bool, turn: Int, at time: Double, still: Bool) {
        let side = on ? 1.0 : 0, size = held && !still ? 1.0 : 0, isNew = link !== e.link || turn > self.turn + 1
        if isNew || !glass { lens = ThumbLens() }
        if glass { lens.aim(LoomToggleDrag.lensPose(lifted: held, unit: unit, around: .zero), still ? nil : LoomToggleDrag.lift, animated: !still, at: time) }
        if still || isNew {
            (growth, pull) = (Track(size), Track(offset))
        }
        (link, self.turn) = (e.link, turn)
        place = side
        lift = growth.aim(size, LoomToggleDrag.lift, at: time)
        self.offset = pull.aim(offset, held ? nil : LoomToggleDrag.lift, at: time)
        isMoving = growth.running || pull.running
    }
}
