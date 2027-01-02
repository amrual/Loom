import CLoomHost
import Foundation
import LoomCore
import LoomUI

final class SwipeIcon {
    let name: String
    let picture: UInt32
    let icon: LoomRevealIcon, isFlipped: Bool
    private(set) var isPlaying = false

    init?(_ button: LoomRustSwipe.Button, using make: LoomRevealIconFactory?) {
        guard let icon = make?(button.id, button.color, button.iconSide, SimpleLayer.screenScale) else { return nil }
        let layer = icon.layer, picture = loom_image_create()
        self.icon = icon
        self.picture = picture
        name = "swipe:\(picture):" + button.id
        isFlipped = layer.affineTransform.d < 0
        let show = { [weak layer] in
            if let image = layer?.picture, PicturePixels.show(image, as: picture) { RenderWindows.current.redraw(56) }
        }
        layer.didChangeContents = show
        show()
    }

    deinit { loom_image_close(picture) }

    func setPlaying(_ playing: Bool) {
        guard isPlaying != playing else { return }
        isPlaying = playing
        icon.setPlaying(playing)
    }
}

final class RowSwipe {
    let instance: Int, id: String
    let icons: [SwipeIcon?]
    fileprivate(set) var isOpen = false

    init(_ row: LoomRustSwipe, icons: [SwipeIcon?]) { (instance, id, self.icons) = (row.instance, row.name, icons) }

    func play(_ playing: [Int]) { icons.enumerated().forEach { $1?.setPlaying(playing.contains($0)) } }
}

final class RowSwipes {
    weak var runtime: LoomRustSession?
    weak var page: RustHostedPage?
    var allows: ((CGFloat) -> Bool)?
    var needsHorizontalStart = false
    var isInverted: () -> Bool = { true }
    private var wheel = ScrollRouter()
    private var isFirst = true
    var makeIcon: LoomRevealIconFactory?
    var onChange: ((String?) -> Void)?
    private var shownId: String?
    private(set) var open: RowSwipe?
    private var closing: [RowSwipe] = []
    private var held: LoomRustSwipe.Held?

    var tracks: Bool { held != nil }
    var tracksRow: Bool { held == .row }
    var tracksReveal: Bool { tracksRow || held == .drag }
    private var shown: [RowSwipe] { (open.map { [$0] } ?? []) + closing }
    var elements: [Element] { shown.compactMap { runtime?.projectedElement(instance: UInt64(truncatingIfNeeded: $0.instance)) } }
    var isEmpty: Bool { open == nil && closing.isEmpty }

    func endWheel() {
        wheel.reset()
        isFirst = true
    }

    func mayBeginRow(dx: Double, dy: Double) -> Bool { !needsHorizontalStart || isFirst && dy == 0 && dx != 0 }

    private func noteChange() {
        let id = (open ?? closing.last)?.id
        guard id != shownId else { return }
        shownId = id
        onChange?(id)
    }

    func picture(named name: String) -> UInt32? {
        guard name.hasPrefix("swipe:") else { return nil }
        return shown.lazy.flatMap(\.icons).compactMap { $0 }.first { $0.name == name }?.picture
    }

    func holds(_ e: Element) -> Bool { !isEmpty && elements.contains { e === $0 || e.isDescendant(of: $0) } }

    func lift() { held = nil }

    @discardableResult
    func close() -> Bool {
        lift()
        return page?.closeRows() == true
    }
}

extension RowSwipes {
    func refusals(dx: Double, dy: Double, precise: Bool) -> (late: Bool, leading: Bool, trailing: Bool) {
        guard precise, abs(dx) > abs(dy), !tracks else { return (false, false, false) }
        return (!mayBeginRow(dx: dx, dy: dy), allows?(1) == false, allows?(-1) == false)
    }

    func take(_ rows: [LoomRustSwipe], held: LoomRustSwipe.Held?) -> [Value]? {
        let old = shown
        var icons: [Value]?
        (self.held, open, closing) = (held, nil, [])
        for row in rows {
            let known = row.asks.isEmpty ? old.first { $0.instance == row.instance } : nil
            let swipe = known ?? RowSwipe(row, icons: row.asks.map { SwipeIcon($0, using: makeIcon) })
            if !row.asks.isEmpty {
                icons = swipe.icons.map { icon in
                    icon.map { .list([.string($0.name), .double(Double($0.icon.size.width)), .double(Double($0.icon.size.height)), .double(Double($0.icon.verticalOffset)), .bool($0.isFlipped)]) } ?? .null
                }
            }
            swipe.isOpen = row.isOpen
            swipe.play(row.plays)
            if row.isActive { open = swipe } else { closing.append(swipe) }
        }
        for swipe in old where !shown.contains(where: { $0 === swipe }) { swipe.play([]) }
        noteChange()
        return icons
    }
}
