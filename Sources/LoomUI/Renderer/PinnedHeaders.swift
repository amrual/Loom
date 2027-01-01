import Foundation
import LoomCore

extension Painter {
    func paints(_ e: Element, at p: CGPoint, in row: Element, of page: RustHostedPage?) -> Bool {
        let covered = covers(e, at: p)
        guard covered || look(e).draws else { return false }
        var node: Element? = e
        while let x = node, x !== row {
            if x.style.opacity <= 0.001 { return false }
            node = x.parent
        }
        return covered || e.kind != .text || page?.text(e, at: p)?.isOnLetters == true
    }

    private func covers(_ e: Element, at p: CGPoint) -> Bool {
        let size = e.frame.size, s = e.style
        if !s.pathData.isEmpty || s.gradient != .null || s.backdrop != .null || (!s.mask.isNull && s.mask.asString?.isEmpty != true) || s.shader != .null { return true }
        if (ink(e)?.a ?? 0) > 0 { return true }
        guard palette.ink(s.borderColor, "separator").a > 0 else { return false }
        if s.borderSides.fields != nil { return Insets(borderSides: s.borderSides).borderRects(in: size).contains { $0.contains(p) } }
        return s.borderWidth > 0 && (p.x < s.borderWidth || p.y < s.borderWidth || p.x >= size.width - s.borderWidth || p.y >= size.height - s.borderWidth)
    }
}
