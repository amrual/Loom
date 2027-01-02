import Foundation

public enum LoomSpokenHeadings {
    public static func find(for controls: [Int], isText: (Int) -> Bool, label: (Int) -> String, text: (Int) -> String?) -> [(control: Int, heading: String)] {
        guard controls.count > 1 else { return [] }
        let candidates = controls.indices.filter { controls[$0] > 0 && isText(controls[$0] - 1) }
        guard !candidates.isEmpty else { return [] }
        let labels = controls.map { Value.string(label($0)) }
        let items: [Value] = candidates.compactMap { index in
            guard let title = text(controls[index] - 1) else { return nil }
            return .list([.int(index), .int(controls[index]), .string(title)])
        }
        guard var reader = loomPageAsk([.string("spokenHeadings"), .list(labels), .list(items)]),
              let count = reader.count() else { return [] }
        return (0..<count).compactMap { _ in
            guard let control = reader.integer(8), let heading = reader.text() else { return nil }
            return (Int(bitPattern: UInt(truncatingIfNeeded: control)), heading)
        }
    }
}
