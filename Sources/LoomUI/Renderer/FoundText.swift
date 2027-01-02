import Foundation
import LoomCore

struct FoundMark {
    public weak var element: Element?
    let rects: [CGRect]
    let ink: Ink
    let text: LoomParsedSpans?

    init(element: Element?, rects: [CGRect], ink: Ink) {
        (self.element, self.rects, self.ink, text) = (element, rects, ink, element?.textRuns)
    }
}

extension Painter {
    func mark(_ marks: [FoundMark]) {
        guard !marks.isEmpty || !found.isEmpty else { return }
        found = Dictionary(grouping: marks.filter { $0.element != nil }) { ObjectIdentifier($0.element!) }
    }

}
