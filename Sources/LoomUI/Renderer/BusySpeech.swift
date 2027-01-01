import CLoomHost
import LoomCore

extension Screen {
    private func isCovered(readsSensitive: Bool) -> Bool {
        sequence(first: self, next: \.parent).contains { screen in
            screen.isWithheld(readsSensitive) || screen.hosting.map { LoomFocusTraversal.isWithheld($0.element, readsSensitive: readsSensitive) } ?? false
        }
    }

    func busyNodes(at time: Double, frame: UInt32 = loom_access_frame(), readsSensitive: Bool = loom_access_screen_reader()) -> (nodes: [Access.Node], next: Double?) {
        var nodes: [Access.Node] = [], next: Double?
        for screen in documents where screen.runtime.hasBusy && !sequence(first: screen, next: \.parent).contains(where: \.isOutsideAccess) {
            let asked: [Value] = [.string("speech"), .int(Int(frame)), .double(time), .bool(screen.isCovered(readsSensitive: readsSensitive))]
            guard var said = screen.hostedPage?.observe(asked), said.take(4) != nil, let lines = said.count() else { continue }
            if lines > 0, said.integer(4) != nil, let word = said.text() {
                nodes.append(Access.Node(element: screen.runtime.root, screen: screen, part: .max, role: .text, label: word, speaks: true))
            }
            if said.byte() == 1, let at = said.double() { next = min(next ?? at, at) }
        }
        return (nodes, next)
    }

    func spokenWord(_ word: String) -> String { LoomAppText("VoiceOver.Common." + word, word).text(localized) }
}
