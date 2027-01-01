import AppKit
import LoomCore
@_spi(LoomTools) import LoomUI

extension LoomPreviewSheet {
    private struct Layout: Decodable {
        struct Cell: Decodable { let label, picture: [Double] }
        let width, height: Int
        let cells: [Cell]
        let labels: [String]
        func rect(_ values: [Double]) -> CGRect { values.count == 4 ? CGRect(x: values[0], y: values[1], width: values[2], height: values[3]) : .zero }
    }

    static func render(_ candidates: [Candidate], output: URL? = nil, make: (Candidate) throws -> LoomDeveloperSession) throws -> Row {
        var tiles = [(image: CGImage, size: CGSize, candidate: Candidate, rows: [Row])]()
        for candidate in candidates {
            let prior = tiles.map { [$0.image.width, $0.image.height] }
            let tile = try autoreleasepool {
                try LoomPlatformView.withSoftwareSnapshot {
                    let session = try make(candidate)
                    try session.playScenario()
                    let view = session.view, size = view.bounds.size
                    guard size.width.isFinite, size.height.isFinite, candidate.scale.isFinite else {
                        throw LoomToolError("Preview exceeds 16 megapixels or cannot render")
                    }
                    let fitsRequest: Row = ["action": "fits", "width": Double(size.width), "height": Double(size.height),
                                            "scale": Double(candidate.scale), "tiles": prior]
                    guard (try? JSONDecoder().decode(Bool.self, from: LoomToolRequest.run("sheet", fitsRequest))) == true,
                          let image = view.snapshotImage(scale: candidate.scale, drawsNativeControls: true) else {
                        throw LoomToolError("Preview exceeds 16 megapixels or cannot render")
                    }
                    return (image: image, size: size, candidate: candidate, rows: view.inspectionRows())
                }
            }
            tiles.append(tile)
        }
        let layout = try JSONDecoder().decode(Layout.self, from: LoomToolRequest.run("sheet", [
            "action": "layout",
            "tiles": tiles.map { [$0.image.width, $0.image.height] },
            "labels": tiles.map { ["label": $0.candidate.label, "width": Double($0.size.width), "height": Double($0.size.height), "scale": Double($0.candidate.scale)] as Row },
        ]))
        guard let canvas = CGContext(data: nil, width: layout.width, height: layout.height, bitsPerComponent: 8, bytesPerRow: 0,
                                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else {
            throw LoomToolError("Could not allocate preview sheet")
        }
        canvas.setFillColor(CGColor(gray: 0.14, alpha: 1))
        canvas.fill(CGRect(x: 0, y: 0, width: layout.width, height: layout.height))
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: canvas, flipped: false)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byTruncatingTail
        let attributes: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 12, weight: .medium), .foregroundColor: NSColor.white, .paragraphStyle: paragraph]
        for (index, tile) in tiles.enumerated() {
            (layout.labels[index] as NSString).draw(in: layout.rect(layout.cells[index].label), withAttributes: attributes)
            canvas.draw(tile.image, in: layout.rect(layout.cells[index].picture))
        }
        NSGraphicsContext.restoreGraphicsState()
        guard let pngData = canvas.makeImage().flatMap({ NSBitmapImageRep(cgImage: $0).representation(using: .png, properties: [:]) }), !pngData.isEmpty else {
            throw LoomToolError("Failed to encode the contact sheet")
        }
        let reportData = try LoomToolRequest.run("sheet", ["action": "reports", "tiles": zip(layout.labels, tiles).map { ["label": $0, "rows": $1.rows] as Row }])
        let reports = try JSONSerialization.jsonObject(with: reportData) as? [Row] ?? []
        var result: Row = ["variants": reports, "width": layout.width, "height": layout.height]
        if let output {
            try pngData.write(to: output, options: .atomic)
            result["png"] = output.path
        } else {
            guard pngData.count <= 2 << 20 else { throw LoomToolError("Reduce the preview size or number of variants") }
            result["images"] = [["base64": pngData.base64EncodedString()]]
        }
        return result
    }
}

extension LoomTheme {
    public var exported: [String: Any] {
        var colors: [String: String] = [:]
        if let srgb = CGColorSpace(name: CGColorSpace.sRGB) {
            for (name, color) in self.colors {
                guard let c = color.converted(to: srgb, intent: .defaultIntent, options: nil), let p = c.components, p.count >= 3 else { continue }
                colors[name] = LoomThemeArtifact.hex(p)
            }
        }
        return LoomThemeArtifact.exported(colors: colors, fontSizes: fontSizes, isDark: isDark)
    }

    public static func exportThemes(_ themes: [(name: String, theme: LoomTheme)], to directory: URL, imageNames: [String]) {
        let lookup = themes.first?.theme.images
        let png: ((String) -> Data?)? = lookup.map { lookup in
            { name in
                guard let image = lookup(name) else { return nil }
                return NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
            }
        }
        LoomThemeArtifact.export(themes.map { ($0.name, $0.theme.exported) }, to: directory, imageNames: imageNames, png: png)
    }

    public static func importThemes(from directory: URL) -> [(name: String, theme: LoomTheme)] {
        let images = directory.appendingPathComponent("images")
        var cache: [String: CGImage?] = [:]
        let lookup: (String) -> CGImage? = { name in
            if let hit = cache[name] { return hit }
            let image = NSImage(contentsOf: images.appendingPathComponent(name + ".png")).flatMap { img -> CGImage? in
                var rect = CGRect(origin: .zero, size: img.size)
                return img.cgImage(forProposedRect: &rect, context: nil, hints: nil)
            }
            cache[name] = image
            return image
        }
        let systemSymbols = ProcessInfo.processInfo.environment["LOOM_SHOT_SYMBOLS"] == "1"
        return LoomThemeArtifact.themes(in: directory).map { name, exported in
            var theme = exported
            let colors = theme.colors
            var symbols = [String: CGImage]()
            theme.images = { key in
                guard systemSymbols else { return lookup(key) }
                if let existing = symbols[key] { return existing }
                guard #available(macOS 11.0, *), let symbol = LoomPreviewSymbol.parse(key),
                      let image = NSImage(systemSymbolName: symbol.name, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: symbol.size, weight: .regular)) else { return lookup(key) }
                let color = colors[symbol.color].flatMap(NSColor.init(cgColor:)) ?? .gray
                let tinted = NSImage(size: image.size, flipped: false) { rect in
                    image.draw(in: rect)
                    color.setFill()
                    rect.fill(using: .sourceIn)
                    return true
                }
                let result = rasterize(tinted, scale: 2)
                symbols[key] = result
                return result
            }
            return (name, theme)
        }
    }

    static func rasterize(_ image: NSImage, scale: CGFloat) -> CGImage? {
        let width = Int((image.size.width * scale).rounded(.up)), height = Int((image.size.height * scale).rounded(.up))
        guard (1...1024).contains(width), (1...1024).contains(height),
              let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                      space: CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB(),
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        context.scaleBy(x: scale, y: scale)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        image.draw(in: CGRect(origin: .zero, size: image.size))
        NSGraphicsContext.restoreGraphicsState()
        return context.makeImage()
    }
}
