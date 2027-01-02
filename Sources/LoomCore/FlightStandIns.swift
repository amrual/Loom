import Foundation
import CLoomBridge

public struct LoomFlightStandInQueue<Poster: AnyObject, Picture: AnyObject> {
    public struct Pass {
        public fileprivate(set) var dropped: [Poster] = [], fading: [Poster] = []
        package fileprivate(set) var next = 0.0
        public var schedulesNext: Bool { next > 0 }
        package fileprivate(set) var duration = 0.0
    }

    private struct Entry {
        weak var poster: Poster?, picture: Picture?
        let until: Double
    }

    private var entries: [Entry] = []
    private var track = LoomFlightTrack()

    public init() {}

    public mutating func add(_ poster: Poster, over picture: Picture, until: Double) {
        entries.append(Entry(poster: poster, picture: picture, until: until))
    }

    public mutating func pollFired() { track.polling = false }

    public mutating func check(at now: Double, covers: (Poster, Picture) -> Bool, isDrawn: (Picture) -> Bool) -> Pass {
        var pass = Pass()
        track.now = now
        track.next = 0
        entries.removeAll { entry in
            guard let poster = entry.poster else { return true }
            let picture = entry.picture
            track.covered = picture.map { covers(poster, $0) } ?? false
            track.until = entry.until
            track.sampled = false
            _ = loom_layer_tracks(nil, 0, LoomLayerSurface(), nil, 0, nil, nil, nil, nil, 0, nil, LoomRowEvent(), nil, &track, nil, nil, nil, nil, 0)
            if track.sample, let picture {
                track.drawn = isDrawn(picture)
                track.sampled = true
                _ = loom_layer_tracks(nil, 0, LoomLayerSurface(), nil, 0, nil, nil, nil, nil, 0, nil, LoomRowEvent(), nil, &track, nil, nil, nil, nil, 0)
            }
            if track.drop { pass.dropped.append(poster) }
            if track.fade { pass.fading.append(poster) }
            return track.drop || track.fade
        }
        pass.next = track.next
        pass.duration = track.duration
        return pass
    }
}

package enum LoomPictureSample {
    package static let side = 8
    package static let bytes = side * side * 4

    package static func isVisible(rgba: Data) -> Bool {
        guard rgba.count >= bytes else { return false }
        return stride(from: rgba.startIndex + 3, to: rgba.startIndex + bytes, by: 4).contains { rgba[$0] > 0 }
    }
}
