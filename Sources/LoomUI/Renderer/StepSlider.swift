import Foundation
import LoomCore

extension Screen {
    public func reportSteps() {
        if drawsRustPage && document.nodes.contains(where: { $0.kind == .stepSlider }) { hostedPointer([[.int(11)]], at: .zero, modifiers: 0) }
        for child in nestedScreens { child.reportSteps() }
    }
}

extension Painter {
    private func markers(_ e: Element) -> [TextBlock] {
        LoomStepOption.markers(e.style.markers).map { type.line("A", palette.face(FontSpec(size: $0)), Ink(0, 0, 0)) }
    }

    func track(_ e: Element) -> LoomStepSliderGeometry {
        let s = e.style
        return LoomStepSliderGeometry(size: e.frame.size, count: s.stepCount, insets: s.logicalPadding, titled: s.stepsTitled, markerWidths: markers(e).map(\.size.width), scale: CGFloat(scale))
    }
}
