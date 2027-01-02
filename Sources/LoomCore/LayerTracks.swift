import CLoomBridge
import LoomGeometry

package struct LoomLayerTrack {
    package static let contentsDuration = 0.2

    package let name, path: String
    package let duration, delay, offset: Double, since: Double?
    package let options: UInt8
    package var isAdditive: Bool { options & 2 != 0 }
    package let updatesGradient: Bool
    package let whole: LoomTiming?, times: [Double], curves: [LoomTiming]
    package let values: [LoomAnimatedValue]

    package static func read(_ record: Value, colors: Int? = nil, isShape: Bool = false, isGradient: Bool = false, color: ((Double) -> LoomColor)? = nil,
                             isContents: Bool = false, pictures: Int = 0) -> (shown: Int, tracks: [LoomLayerTrack]) {
        let surface = LoomLayerSurface(colors: colors ?? 0, pictures: pictures, is_shape: isShape, is_gradient: isGradient, is_contents: isContents, mixes_color: color != nil)
        let input = LoomRustPacket.compactRecord(record)
        var buffer = [UInt8](repeating: 0, count: 4096)
        let answer = loom_layer_tracks(input, input.count, surface, &buffer, buffer.count, nil, nil, nil, nil, 0, nil, LoomRowEvent(), nil, nil, nil)
        guard answer.state == LOOM_BRIDGE_DONE, let bytes = answer.id == 0 ? buffer : try? answer.bytes() else { return (0, []) }
        var reader = LoomRustReader(bytes, count: answer.length)
        guard let shown = reader.count(), let tracks = reader.items({ LoomLayerTrack(&$0, color: color) }) else { return (0, []) }
        return (shown, tracks)
    }

    init(_ track: LoomSlotTrack, _ path: String, isAdditive: Bool = false, stays: Bool, value: ([Double]) -> LoomAnimatedValue) {
        (name, self.path, duration, delay, offset, since, whole, curves) = ("", path, track.span[1], 0, 0, nil, nil, [])
        options = 32 | (isAdditive ? 2 : 0) | (stays ? 4 | 64 : 0)
        updatesGradient = false
        (times, values) = (track.times, track.values.map(value))
    }

    private enum Format: UInt8 { case scalar, point, size, transform, color, endPoint, locations }

    private init?(_ reader: inout LoomRustReader, color: ((Double) -> LoomColor)?) {
        func flag() -> Bool { reader.byte() == 1 }
        func numbers() -> [Double]? { reader.items(minimum: 8) { $0.double() } }
        func curve(_ reader: inout LoomRustReader) -> LoomTiming? {
            guard let a = reader.double(), let b = reader.double(), let c = reader.double(), let d = reader.double() else { return nil }
            return .bezier(a, b, c, d)
        }
        guard let name = reader.text(), let path = reader.text(), let duration = reader.double(), let delay = reader.double(), let offset = reader.double() else { return nil }
        (self.name, self.path, self.duration, self.delay, self.offset) = (name, path, duration, delay, offset)
        guard let options = reader.byte(), let format = reader.byte().flatMap(Format.init(rawValue:)) else { return nil }
        self.options = options
        updatesGradient = format == .endPoint || format == .locations
        let hasMoment = flag(), isWhole = flag()
        since = hasMoment ? reader.double() : nil
        whole = isWhole ? curve(&reader) : nil
        guard let times = numbers(), let curves = reader.items(minimum: 32, curve), let width = reader.count(), let numbers = numbers() else { return nil }
        (self.times, self.curves) = (times, curves)
        let n = numbers, starts = stride(from: 0, to: n.count, by: max(1, width))
        switch format {
        case .point, .endPoint: values = starts.map { .point(CGPoint(x: n[$0], y: n[$0 + 1])) }
        case .size: values = starts.map { .size(CGSize(width: n[$0], height: n[$0 + 1])) }
        case .color:
            guard let color else { return nil }
            values = n.map { .color(color($0)) }
        case .transform:
            values = starts.map { .transform(LoomTransform3D(m11: n[$0], m12: n[$0 + 1], m13: n[$0 + 2], m14: n[$0 + 3], m21: n[$0 + 4], m22: n[$0 + 5], m23: n[$0 + 6], m24: n[$0 + 7],
                                                           m31: n[$0 + 8], m32: n[$0 + 9], m33: n[$0 + 10], m34: n[$0 + 11], m41: n[$0 + 12], m42: n[$0 + 13], m43: n[$0 + 14], m44: n[$0 + 15])) }
        case .locations: values = starts.map { .numbers(Array(n[$0 ..< $0 + width])) }
        case .scalar: values = n.map { .number($0) }
        }
    }

    package func key(_ key: String) -> String { name.isEmpty ? key : key + "." + name }
}
