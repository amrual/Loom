import Foundation
import LoomCore

extension TextSystem: LoomRustMeasurer {
    package func pageMeasurement(_ kind: UInt32, _ request: LoomRustReader) -> [UInt8]? {
        var request = request
        switch kind {
        case 0, 10:
            guard let extent = request.double(), kind == 10 || request.integer(8) != nil else { return nil }
            var fallback = request, style = Style()
            guard let leaf = request.readLeaf(into: &style) else { return nil }
            if kind == 10, leaf.kind == .textField {
                let field = Element.hostedTarget(nil, node: 0, locals: [], style: style, font: leaf.font, foreground: leaf.foreground)
                return fieldBaseline(field, height: extent).map { LoomRustPacket.size(CGSize(width: 0, height: $0)) }
            }
            let width = kind == 10 ? Double.infinity : extent
            let maxWidth: CGFloat = width.isFinite ? CGFloat(width) : .greatestFiniteMagnitude
            let size: CGSize, broke: Bool?, baseline: CGFloat?
            if !style.hasCounter {
                let box = self.box(style, font: leaf.font, foreground: leaf.foreground, maxWidth: maxWidth)
                (size, broke, baseline) = (box.size, textBrokeLines(box), box.origins.first?.y)
            } else {
                guard let rows = fallback.rows(), let made = Element.detached(rows, vectors: [], contentOnly: true) else { return nil }
                (size, broke, baseline) = withExtendedLifetime(made.ancestors) { (measureText(made.element, maxWidth: maxWidth), textBrokeLines(made.element), firstBaseline(made.element)) }
            }
            if kind == 10 { return baseline.map { LoomRustPacket.size(CGSize(width: 0, height: $0)) } }
            var out = LoomRustPacket.size(size)
            out[5] = 3
            out.append(broke == true ? 2 : broke == false ? 1 : 0)
            guard let baseline, (0...1e7).contains(baseline), !width.isFinite || broke == false && size.width < maxWidth else { return out }
            out[5] = 4
            out.append(4)
            for shift in stride(from: 0, to: 64, by: 8) { out.append(UInt8(truncatingIfNeeded: Double(baseline).bitPattern &>> shift)) }
            return out
        case 1: var style = Style(); return request.readLeaf(into: &style).map { LoomRustPacket.size(self.imageSize(style, font: $0.font)) }
        case 18: return [LoomGlassWaves.available && LoomGlassWaves.enabled() ? 1 : 0]
        case 14, 17, 19, 28:
            var style = Style()
            let hit = kind == 17 || kind == 19 ? request.rect() : nil
            let area = kind == 28 ? request.rect() : nil
            guard let leaf = request.readLeaf(into: &style) else { return nil }
            guard hit != nil || style.rawText.utf16.count <= (area == nil ? 128 : 4096) else { return nil }
            let box = self.box(style, font: leaf.font, foreground: leaf.foreground, maxWidth: hit?.width ?? area?.width ?? .greatestFiniteMagnitude)
            if let hit {
                let o = TextLayer.origin(box, bounds: hit, inset: Insets(), align: style.pageTextFlow.align)
                let p = CGPoint(x: hit.minX - o.x, y: hit.minY - o.y), hidden = box.spoiler(at: p)
                if kind == 17 { return [hidden ? 1 : 0] }
                let actions = box.actions.enumerated().map { index, action -> Value in
                    let frames = box.actionRects(index).map { Value.list([.double($0.minX), .double($0.minY), .double($0.width), .double($0.height)]) }
                    return .list([.bool(action.range == nil), .string(action.id), action.payload, .string(action.cursor), .list(frames)])
                }
                let geometry: Value = actions.isEmpty ? .null : .list([.double(o.x), .double(o.y), .list(actions)])
                let link = box.linkHit(at: p).map { hit -> Value in
                    guard let header = hit.header else { return .string(hit.target) }
                    return .list([.string(hit.target), .string(header), LoomTextMeasure.rectValue(hit.frame.offsetBy(dx: o.x, dy: o.y))])
                }
                return LoomRustPacket(.list([.bool(hidden), link ?? .null, geometry])).bytes
            }
            if let area {
                let offset = TextLayer.origin(box, bounds: area, inset: Insets(), align: style.pageTextFlow.align)
                let rows: [Value] = zip(box.lines, box.origins).map { line, origin in
                    let range = line.characterRange
                    let runs = leaf.kind != .text && line.mixesDirections ? line.directionRuns : []
                    let places = (range.location ... NSMaxRange(range)).flatMap { unit -> [Value] in
                        let x = area.minX + offset.x + origin.x, place = line.caret(at: unit).primary
                        if leaf.kind == .text { return [.double(x + place)] }
                        let next = runs.first { $0.range.location == unit }, last = runs.first { NSMaxRange($0.range) == unit }
                        let leading = next.flatMap { $0.isRightToLeft ? $0.extent?.maxX : $0.extent?.minX }
                        let trailing = last.flatMap { $0.isRightToLeft ? $0.extent?.minX : $0.extent?.maxX }
                        return [.double(x + (leading ?? place)), .double(x + (trailing ?? place))]
                    }
                    let metrics = line.metrics
                    return .list([.int(range.location), .double(area.minY + offset.y + origin.y - metrics.ascent),
                                  .double(metrics.ascent + metrics.descent), .list(places),
                                  .double(metrics.ascent), .double(metrics.leading), .double(box.lineHeight)])
                }
                return LoomRustPacket(.list(rows)).bytes
            }
            guard let line = box.lines.first, let origin = box.origins.first else { return nil }
            let offsets = (0 ..< box.string.length).map { Value.double(Double(line.caret(at: $0).primary)) }
            return LoomRustPacket(.list([.double(box.size.width), .double(box.size.height), .double(origin.x), .list(offsets)])).bytes
        case 30:
            var style = Style()
            guard let leaf = request.readLeaf(into: &style) else { return nil }
            let box = self.box(style, font: leaf.font, foreground: leaf.foreground, maxWidth: .greatestFiniteMagnitude)
            let spoilers = box.spoilers.map { Value.list([.int($0.location), .int($0.length)]) }
            return LoomRustPacket(.list([.bool(!box.actions.isEmpty), .string(box.string as String), box.spokenLinks, .list(spoilers)])).bytes
        case 31:
            var style = Style()
            guard let width = request.double(), let height = request.double(), let isOpen = request.byte(), let leaf = request.readLeaf(into: &style) else { return nil }
            return LoomRustPacket(foundInk(style, font: leaf.font, foreground: leaf.foreground, size: CGSize(width: width, height: height), revealed: isOpen != 0)).bytes
        case 25:
            var style = Style()
            guard let area = request.rect(), let bytes = request.counts(), bytes.count.isMultiple(of: 2),
                  let leaf = request.readLeaf(into: &style) else { return nil }
            let box = box(style, font: leaf.font, foreground: leaf.foreground, maxWidth: area.width)
            guard LoomGlyphAtlas.supports(box) else { return nil }
            let text = box.string as String
            let ends = bytes.compactMap { text.utf8.index(text.startIndex, offsetBy: $0, limitedBy: text.endIndex)?.utf16Offset(in: text) }
            guard ends.count == bytes.count else { return nil }
            let ranges = stride(from: 0, to: ends.count, by: 2).map { NSRange(location: ends[$0], length: max(0, ends[$0 + 1] - ends[$0])) }
            let origin = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: area.size), inset: Insets(), align: style.textAlign)
            var line = 0
            return LoomRustPacket(.list(zip(ranges, box.embeddedRects(ranges)).map { range, rect in
                while line < box.lines.count && NSMaxRange(box.lines[line].characterRange) <= range.location { line += 1 }
                guard let rect, line < box.lines.count else { return .null }
                return .list([.int(line), .double(origin.x + rect.minX), .double(origin.y + rect.minY), .double(rect.width), .double(rect.height)])
            })).bytes
        default: return nil
        }
    }

    func foundInk(_ style: Style, font: FontSpec, foreground: ColorRef?, size: CGSize, revealed: Bool) -> Value {
        let key = key(style, font: font, foreground: foreground)
        guard !key.secret else { return .int(0) }
        guard key.host == nil else { return .int(2) }
        let box = box(style, font: font, foreground: foreground, maxWidth: size.width)
        let origin = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: size), inset: Insets(), align: style.pageTextFlow.align)
        return box.ink(at: origin, revealed: revealed, color: theme.color(foreground, default: "text"))
    }
}
