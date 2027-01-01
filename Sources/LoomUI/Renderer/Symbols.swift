import CLoomHost
import Foundation
import LoomCore

struct SystemSymbol {
    struct Look: Hashable {
        let name: String
        let points: Double
        let weight: Double
    }

    static let limit = 256
    let id: UInt32
    let size: CGSize

    init?(_ name: String, points: Double, weight: Double, scale: Double = 1) {
        let made = loom_image_symbol(name, Float(points), Float(weight), Float(scale), false)
        guard made.id != 0 else { return nil }
        (id, size) = (made.id, CGSize(width: Double(made.w), height: Double(made.h)))
    }
}

extension Images {
    func drawsSymbol(_ name: String) -> Bool { Self.isSymbol(name) && (holds(name) || hasSystemSymbol(name)) }

    func systemSymbol(_ name: String, points: Double, weight: Double) -> CGSize? {
        guard Self.isSymbol(name), name.utf8.count <= 128, !holds(name) else { return nil }
        return cachedSymbol(SystemSymbol.Look(name: name, points: max(1, (points * 2).rounded() / 2), weight: weight))
    }

    func hasSystemSymbol(_ name: String) -> Bool {
        Self.isSymbol(name) && name.utf8.count <= 128 && cachedSymbol(SystemSymbol.Look(name: name, points: 16, weight: 400)) != nil
    }

    private func cachedSymbol(_ look: SystemSymbol.Look) -> CGSize? {
        if let known = symbols[look] { return known }
        if symbols.count >= SystemSymbol.limit { symbols.removeAll() }
        let size = SystemSymbol(look.name, points: look.points, weight: look.weight).map {
            loom_image_symbol_close($0.id)
            return $0.size
        }
        symbols[look] = .some(size)
        return size
    }

    func symbolSize(_ name: String, _ e: Element) -> CGSize? {
        guard let style = LoomSymbolStyle.style(from: e.style.symbol, isSymbol: Self.isSymbol(name)), style.size > 0 else { return nil }
        let weight = Palette.weight(style.weight ?? e.effectiveFont.weight ?? "regular")
        return systemSymbol(name, points: Double(style.size), weight: weight) ?? size(name).flatMap(style.natural)
    }
}
