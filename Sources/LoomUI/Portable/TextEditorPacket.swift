import CLoomBridge
import Foundation
import LoomCore

struct TextEditorPacket {
    private(set) var bytes: [UInt8] = []

    static func finite(_ value: CGFloat) -> CGFloat {
        let limit = CGFloat.greatestFiniteMagnitude
        return value.isNaN ? 0 : max(-limit, min(limit, value))
    }

    mutating func byte(_ value: UInt8) { bytes.append(value) }

    mutating func append(_ other: Self) { bytes.append(contentsOf: other.bytes) }

    mutating func color(_ color: LoomColor?) {
        some(color?.srgbComponents) { packet, rgba in
            for index in 0..<4 { packet.number(CGFloat(min(1, max(0, rgba[index])))) }
        }
    }

    mutating func flag(_ value: Bool) { bytes.append(value ? 1 : 0) }

    mutating func count(_ value: Int) {
        let value = UInt32(truncatingIfNeeded: value)
        for shift in stride(from: UInt32(0), to: 32, by: 8) { bytes.append(UInt8(truncatingIfNeeded: value >> shift)) }
    }

    mutating func number(_ value: CGFloat) {
        let bits = Double(Self.finite(value)).bitPattern
        for shift in stride(from: UInt64(0), to: 64, by: 8) { bytes.append(UInt8(truncatingIfNeeded: bits >> shift)) }
    }

    mutating func numbers(_ values: CGFloat...) { values.forEach { number($0) } }

    mutating func text(_ value: String) {
        count(value.utf8.count)
        bytes.append(contentsOf: value.utf8)
    }

    mutating func units(_ values: some Collection<UInt16>) {
        count(values.count)
        bytes.reserveCapacity(bytes.count + values.count * 2)
        for value in values {
            bytes.append(UInt8(truncatingIfNeeded: value))
            bytes.append(UInt8(truncatingIfNeeded: value >> 8))
        }
    }

    mutating func range(_ value: NSRange) {
        count(value.location)
        count(NSMaxRange(value))
    }

    mutating func point(_ value: CGPoint) { numbers(value.x, value.y) }
    mutating func rect(_ value: CGRect) { numbers(value.minX, value.minY, value.width, value.height) }

    mutating func list<Items: Collection>(_ items: Items, _ write: (inout Self, Items.Element) -> Void) {
        count(items.count)
        for item in items { write(&self, item) }
    }

    mutating func some<Item>(_ item: Item?, _ write: (inout Self, Item) -> Void) {
        flag(item != nil)
        if let item { write(&self, item) }
    }

    mutating func font(_ font: LoomFont) {
        let face = LoomTextShapers.current.face(of: font)
        text(face?.family ?? font.familyName ?? "")
        text(font.familyName ?? "")
        text(face?.features ?? "")
        numbers(CGFloat(face?.size ?? Double(font.pointSize)), CGFloat(face?.weight ?? 400))
        count(Int(face?.flags ?? 0))
        flag(font.isMonospaced)
        numbers(font.ascender, font.descender, font.leading, font.underlinePosition, font.underlineThickness)
    }

    mutating func paragraph(_ style: TextEditorParagraphStyle) {
        byte(style.alignment.map { UInt8($0.rawValue + 1) } ?? 0)
        flag(style.isJustified)
        some(style.baseIsRightToLeft) { $0.flag($1) }
        numbers(style.firstIndent, style.indent, style.tailIndent, style.lineSpacing, style.spacingBefore, style.spacing)
        numbers(style.lineHeightMultiple, style.minimumLineHeight, style.maximumLineHeight)
    }
}

extension LoomRustReader {
    mutating func flag() -> Bool? { byte().map { $0 != 0 } }

    mutating func point() -> CGPoint? {
        guard let x = double(), let y = double() else { return nil }
        return CGPoint(x: x, y: y)
    }

    mutating func range() -> NSRange? {
        guard let start = count(), let end = count(), start <= end else { return nil }
        return NSRange(location: start, length: end - start)
    }

    mutating func some<Item>(_ read: (inout Self) -> Item?) -> Item?? {
        guard let holds = flag() else { return nil }
        guard holds else { return .some(nil) }
        return read(&self).map { .some($0) }
    }
}
