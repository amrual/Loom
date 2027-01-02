import Foundation
import LoomApp; import LoomCore

class LoomInlineEmoji {
    private struct Key: Equatable {
        let id: String, size: CGSize, scale: CGFloat?, tint: LoomColor?
    }

    private struct Slot {
        let layer: LoomPlatformLayer, key: Key
        var request: LoomImageRequest?
        let media: LoomInlineMedia?
        var isKnown = false, playable = false, concealed = false
        var generation: UInt32

        func stop() {
            request?.cancel()
            if playable { media?.setPlayable(false) }
            media?.enter(nil)
        }
    }

    private(set) weak var parent: LoomPlatformLayer?
    private var slots: [Slot] = []
    var covers: [LoomDustLayer] = []
    private var bounds = CGRect.null

    var isEmpty: Bool { slots.isEmpty }
    var hasMedia: Bool { slots.contains { $0.media != nil } }
    var hasConcealed: Bool { slots.contains { $0.concealed } }
    var layers: [(layer: LoomPlatformLayer, isKnown: Bool)] { slots.map { ($0.layer, $0.isKnown) } }

    static func isConcealed(_ rect: CGRect, by spoilers: [CGRect]) -> Bool {
        let center = CGRect(x: rect.midX, y: rect.midY, width: 1, height: 1)
        return spoilers.contains { center.intersects($0) }
    }

    func update(_ items: [(rect: CGRect, id: String, spoiler: Bool)], at origin: CGPoint, in parent: LoomPlatformLayer, revealed: Bool, tint: LoomColor,
                images: LoomImageSource?, themed pictures: ((String) -> LoomPixelImage?)?, host: LoomHost?, own: ((String, LoomInlineMedia?, CGSize) -> LoomInlineMedia?)? = nil) -> Bool {
        self.parent = parent
        let scale = parent.contentsScale
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        while slots.count > items.count { remove(slots.removeLast()) }
        var needsPlaybackCheck = false
        bounds = .null
        for (i, item) in items.enumerated() {
            let frame = item.rect.offsetBy(dx: origin.x, dy: origin.y), concealed = item.spoiler && !revealed
            bounds = i == 0 ? frame : bounds.union(frame)
            defer {
                if slots[i].concealed != concealed {
                    slots[i].concealed = concealed
                    slots[i].layer.opacity = concealed ? 0 : 1
                    if concealed { slots[i].layer.removeAnimation(forKey: "opacity") }
                    else if item.spoiler { slots[i].layer.animateAlpha(from: 0, to: 1, duration: SpoilerDustPlan.fadeDuration) }
                    if concealed, slots[i].playable {
                        slots[i].playable = false
                        slots[i].media?.setPlayable(false)
                    } else if !concealed, slots[i].media != nil {
                        needsPlaybackCheck = true
                    }
                }
            }
            let old = i < slots.count ? slots[i] : nil
            func key(hosted: Bool) -> Key { Key(id: item.id, size: frame.size, scale: hosted && !item.id.hasPrefix("frames:") ? nil : scale, tint: hosted ? tint : nil) }
            func position(_ layer: LoomPlatformLayer) {
                if layer.frame != frame { layer.frame = frame }
                if layer.contentsScale != scale { layer.contentsScale = scale }
            }
            if let old, old.key == key(hosted: old.media != nil) { position(old.layer); continue }
            let generation = (old?.generation ?? 0) &+ 1
            if let old {
                slots[i].generation = generation
                old.stop()
            }
            let media = own?(item.id, old?.key.id == item.id ? old?.media : nil, frame.size) ?? images?.inlineMedia(item.id, size: frame.size, tint: tint)
            let layer = media?.inlineLayer
            let target = layer ?? (old?.media == nil ? old?.layer : nil) ?? LoomPlatformLayer()
            if layer == nil { target.contentsGravity = .resize }
            position(target)
            let next = Slot(layer: target, key: key(hosted: layer != nil), media: layer == nil ? nil : media, isKnown: layer != nil,
                            concealed: target === old?.layer && old?.concealed == true, generation: generation)
            if let old {
                if target !== old.layer { parent.replaceSublayer(old.layer, with: target) }
                slots[i] = next
            } else {
                parent.addSublayer(target)
                slots.append(next)
            }
            if let media = next.media {
                media.enter(host)
                needsPlaybackCheck = true
                continue
            }
            if item.id.contains(":"), let themed = pictures?(item.id) {
                target.contents = themed
                slots[i].isKnown = true
                continue
            }
            let name = "emoji:" + item.id
            slots[i].isKnown = images?.handles(name) == true
            guard let images, slots[i].isKnown else {
                target.contents = nil
                continue
            }
            if old?.key.id != item.id { target.contents = nil }
            var loading = true
            let request = images.loadImage(name, size: frame.size, scale: scale) { [weak self, weak target] image, _ in
                let show: () -> Void = { self?.show(image, on: target, at: i, generation: generation) }
                guard Thread.isMainThread else { return DispatchQueue.main.async(execute: show) }
                guard !loading, LoomFrameCommit.queuesHostWork || LoomFrameCommit.waitsForFrame() else { return show() }
                LoomFrameCommit.perform(show)
            }
            loading = false
            slots[i].request = request
        }
        return needsPlaybackCheck
    }

    private func show(_ image: LoomPixelImage?, on target: LoomPlatformLayer?, at index: Int, generation: UInt32) {
        guard let target, slots.indices.contains(index), slots[index].layer === target, slots[index].generation == generation else { return }
        LoomLayerTransaction.still { target.contents = image }
    }

    func updatePlayback(visible: CGRect?, place: (CGRect) -> CGRect) {
        let padded = visible.map { _ in place(bounds).insetBy(dx: -0.01, dy: -0.01) } ?? .null
        let all = visible.map { !padded.isNull && !$0.isNull && padded.minX >= $0.minX && padded.minY >= $0.minY && padded.maxX <= $0.maxX && padded.maxY <= $0.maxY } ?? false
        let partial = !all && visible.map(padded.intersects) == true
        for i in slots.indices {
            if !partial, all == slots[i].playable { continue }
            guard let media = slots[i].media, !slots[i].concealed else { continue }
            let playable = all || (partial && visible.map { place(slots[i].layer.frame).intersects($0) } == true)
            guard playable != slots[i].playable else { continue }
            slots[i].playable = playable
            media.setPlayable(playable)
        }
    }

    func reveal(_ show: (LoomPlatformLayer) -> Void) -> Bool {
        var needsPlaybackCheck = false
        for i in slots.indices where slots[i].concealed {
            slots[i].concealed = false
            slots[i].layer.opacity = 1
            show(slots[i].layer)
            if slots[i].media != nil { needsPlaybackCheck = true }
        }
        return needsPlaybackCheck
    }

    private func remove(_ slot: Slot) {
        slot.stop()
        LoomFrameCommit.retire(slot.layer)
        slot.layer.removeFromSuperlayer()
    }

    deinit { removeAll() }

    func removeAll() {
        for slot in slots { remove(slot) }
        for cover in covers { cover.removeFromSuperlayer() }
        slots = []
        covers = []
    }
}
