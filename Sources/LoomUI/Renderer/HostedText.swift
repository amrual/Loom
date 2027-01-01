import Foundation
import LoomCore

public final class HostedText {
    struct Piece {
        let span: Span, ink: Ink?
        let x: Double, baseline: Double, line: Int
        let units: Range<Int>, isMark: Bool
    }

    enum Step {
        case fill(CGRect, Ink)
        case letters(Piece)
    }

    typealias Tile = (picture: FlightPicture, frame: CGRect)
    typealias Tiles = (_ visible: CGRect, _ scale: Double, _ ink: Ink) -> [Tile]?

    struct Action {
        let id: String
        let payload: Value
        let cursor: String
        let label: () -> String
        let isArea: Bool
        let frames: [CGRect]
    }

    func hit(at p: CGPoint, in e: Element) -> LoomTextActionHit? {
        let origin = origin(in: e), p = CGPoint(x: p.x - origin.x, y: p.y - origin.y)
        return LoomTextActionRules.firstHit(in: actions, isArea: \.isArea) { _, action in action.frames.first { $0.contains(p) } }.map { hit($0.index, in: e, frame: $0.frame) }
    }

    func hit(_ index: Int, in e: Element, frame: CGRect) -> LoomTextActionHit {
        let action = actions[index], origin = origin(in: e)
        return LoomTextActionHit(element: e, index: index, id: action.id, payload: action.payload, cursor: action.cursor, frame: frame.offsetBy(dx: origin.x, dy: origin.y))
    }

    let generation: UInt64
    let text: String
    var frames: (NSRange) -> [CGRect]
    let size: CGSize, baseline: CGFloat?, lines: Int
    let shapedLines: Zip2Sequence<[LoomShapedLine], [CGPoint]>
    let splitsLetters: Bool
    let steps: [Step]
    private let editor: LoomHostTextLayout.Editor?
    let tiles: Tiles?, pictureTiles: Tiles
    let links: [(text: String, target: String, range: Range<Int>, frames: [CGRect])]
    let actions: [Action]
    let spoilers: [CGRect], spoilerInk: Ink?
    let reveal: (() -> Void)?
    let emoji: [InlineEmoji.Item], emojiInk: Ink?
    let before: (text: HostedText, since: Double)?
    private let uncovered: ((text: HostedText, since: Double)) -> HostedText

    init(_ layout: LoomHostTextLayout, generation: UInt64, palette: Palette, before: (text: HostedText, since: Double)? = nil) {
        self.generation = generation
        editor = layout.editor
        let string = layout.string as String
        (text, frames) = (string, layout.frames)
        (size, baseline, lines) = (layout.size, layout.origins.first?.y, layout.lines.count)
        (shapedLines, splitsLetters) = (zip(layout.lines, layout.origins), layout.splitsLetters)
        steps = layout.steps.flatMap { step -> [Step] in
            switch step {
            case let .fill(rect, color): return Ink(color).map { [.fill(rect, $0)] } ?? []
            case let .letters(pieces):
                return pieces.map { piece in
                    let mark = piece.isRightToLeft && !LoomTextDirection.startsRightToLeft(piece.text) ? "\u{200F}" : ""
                    var span = Span(text: mark + piece.text, face: palette.face(FontSpec(piece.style.font)), kern: Double(piece.style.kern))
                    if piece.style.font.isItalic { span.flags |= 1 }
                    if piece.style.underline { span.flags |= 2 }
                    if piece.style.strikethrough { span.flags |= 4 }
                    return .letters(Piece(span: span, ink: piece.style.color.flatMap(Ink.init), x: Double(piece.frame.minX), baseline: Double(piece.baseline), line: piece.line,
                                          units: piece.range.location..<NSMaxRange(piece.range), isMark: piece.isMark))
                }
            }
        }
        let pictures = LoomHostTextTiles(layout) { FlightPicture($0) }
        pictureTiles = { visible, scale, ink in
            pictures.tiles(in: visible, scale: CGFloat(scale), color: .loomSRGB(red: ink.r, green: ink.g, blue: ink.b, alpha: ink.a))
        }
        tiles = layout.splitsLetters || layout.decoration == nil && layout.backgroundFills.isEmpty && layout.fills.isEmpty && layout.lineFills.allSatisfy(\.isEmpty) ? nil : pictureTiles
        let drawn = layout.frames(of: layout.links.map(\.range) + layout.actions.compactMap(\.range))
        links = zip(layout.links, drawn).compactMap { link, frames in
            guard let range = string.bytes(link.range) else { return nil }
            return (layout.string.substring(with: link.range), link.target, range, frames)
        }
        var found = drawn.dropFirst(layout.links.count).makeIterator()
        actions = layout.actions.map { action in
            Action(id: action.id, payload: action.payload, cursor: action.cursor, label: { [text = layout.string] in action.spokenLabel(in: text) },
                   isArea: action.range == nil, frames: action.frames { _ in found.next() ?? [] })
        }
        (spoilers, spoilerInk, reveal) = (layout.spoilers.map(\.rect), layout.spoilerColor.flatMap(Ink.init), layout.onSpoilerReveal)
        (emoji, emojiInk) = (layout.emojiRects, layout.inlineMediaTint.flatMap(Ink.init))
        self.before = before
        uncovered = { HostedText(layout.withSpoilers([], color: nil), generation: generation, palette: palette, before: $0) }
    }

    func rustSteps(at origin: CGPoint, current: Ink?, covers: Bool) -> [Value] {
        func rgba(_ ink: Ink) -> [Value] { [ink.r, ink.g, ink.b, ink.a].map { .double(min(1, max(0, $0))) } }
        func rect(_ r: CGRect, _ tag: Int, _ ink: Ink?) -> Value {
            .list([.int(tag), .double(Double(r.minX + origin.x)), .double(Double(r.minY + origin.y)), .double(Double(r.width)), .double(Double(r.height))] + (ink.map(rgba) ?? [.null]))
        }
        if let editor {
            let showing: Value = editor.showing.map { .list([.int($0.location), .int(NSMaxRange($0))]) } ?? .null
            return [.list([.int(3), .int(Int(truncatingIfNeeded: editor.id)), .double(Double(editor.area.minY)), .double(Double(editor.area.height)),
                           .double(Double(editor.scale)), showing, .double(Double(origin.x)), .double(Double(origin.y)),
                           current.map { .list(rgba($0)) } ?? .null])]
        }
        var encoded: [Value] = current == nil && tiles != nil ? [] : steps.map { step in
            switch step {
            case let .fill(frame, ink): return rect(frame, 0, ink)
            case let .letters(p):
                let s = p.span, f = s.face, color: Value = (p.ink ?? current).map { .list(rgba($0)) } ?? .null
                return .list([.int(1), .string(s.text), .string(f.family), .double(f.size), .double(f.weight), .string(LoomFontFeatures.tags(of: f.features) ?? ""), .double(s.kern), .int(Int(s.flags | (f.tabular ? 8 : 0))), color, .double(p.x + Double(origin.x)), .double(p.baseline + Double(origin.y))])
            }
        }
        if covers { encoded += spoilers.map { rect($0, 2, spoilerInk ?? current) } }
        return encoded
    }

    func rustPacket(id: String, generation: Int64) -> Value {
        let encoded = rustSteps(at: .zero, current: nil, covers: true)
        return .list([.string(id), .int(Int(truncatingIfNeeded: generation)), .int(0), .double(Double(size.width)), .double(Double(size.height)), baseline.map { .double(Double($0)) } ?? .null, .int(lines), .list(encoded)])
    }

    func uncovered(at time: Double) -> HostedText {
        reveal?()
        return uncovered((self, time))
    }

    static func origin(of size: CGSize, _ e: Element, in inner: CGRect) -> CGPoint {
        let room = max(0, inner.width - size.width)
        let lead = e.style.textAlign == .center ? room / 2 : e.style.textAlign == .end ? room : 0
        return CGPoint(x: inner.minX + lead.rounded(), y: inner.minY + max(0, ((inner.height - size.height) / 2).rounded()))
    }

    func origin(in e: Element) -> CGPoint {
        let s = e.style
        return Self.origin(of: size, e, in: CGRect(x: s.padding.leading, y: s.padding.top, width: e.frame.width - s.padding.horizontal,
                                                   height: e.frame.height - s.padding.top - s.padding.bottom))
    }

    func linkFrame(_ frames: [CGRect], in e: Element) -> CGRect {
        let origin = origin(in: e)
        return frames.reduce(CGRect.null) { $0.union($1) }.offsetBy(dx: origin.x, dy: origin.y)
    }

    func text(at p: CGPoint, in e: Element) -> PointedText {
        let origin = origin(in: e), p = CGPoint(x: p.x - origin.x, y: p.y - origin.y)
        let link = links.first { $0.frames.contains { $0.insetBy(dx: 0, dy: -1).contains(p) } }
        return PointedText(text: text, isInside: p.x >= 0 && p.y >= 0 && p.x <= size.width && p.y <= size.height, isConcealed: spoilers.contains { $0.contains(p) },
                           touchesSpoiler: spoilers.contains { $0.insetBy(dx: 0, dy: -1).contains(p) }, link: link.map { ($0.target, nil, $0.range, linkFrame($0.frames, in: e)) })
    }
}

@_spi(LoomDesktop) import LoomUI

final class LabelShaper: LoomTextShaper {
    private let shaper = HostTextShaper()
    private let backgroundShaper = HostTextShaper()
    private let backgroundLock = NSLock()
    private let palette: Palette

    init(_ palette: Palette) { self.palette = palette }

    func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
        func shaped(by shaper: HostTextShaper) -> [LoomGlyphCluster] {
            shaper.clusters(of: text, style: shaper.style(palette.face(FontSpec(style.font)), italic: style.font.isItalic, kern: Double(style.kern)))
        }
        return Thread.isMainThread ? shaped(by: shaper) : backgroundLock.withLock { shaped(by: backgroundShaper) }
    }

    func readingParts(of text: String) -> [LoomReadingPart] { shaper.readingParts(of: text) }

    func face(of font: LoomFont) -> LoomShapedFace? {
        let face = palette.face(FontSpec(font))
        return LoomShapedFace(family: face.family, size: face.size, weight: face.weight, flags: (font.isItalic ? 1 : 0) | face.flags, features: LoomFontFeatures.tags(of: face.features) ?? "")
    }

    func mask(of text: String, font: LoomFont, scale: CGFloat, x: CGFloat) -> LoomTextMask? {
        let face = palette.face(FontSpec(font))
        guard (0.5...8).contains(scale), face.size == Double(font.pointSize) else { return nil }
        return shaper.mask(of: text, face, italic: font.isItalic, scale: Float(scale), x: Float(x))
    }
}
