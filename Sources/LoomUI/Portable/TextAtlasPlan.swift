import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

struct LoomTextAtlasPlan<Run: LoomClusteredRun> {
    struct Cluster {
        let run: Run
        let glyphs: Range<Int>
        let line: Int
        var clip: CGRect
        var shift: CGPoint
    }

    private(set) var clusters: [Cluster] = []
    private(set) var glyphs: [LoomTextMorphLetter] = []
    private(set) var cells: [LoomTextMorphCell] = []
    private(set) var width = 0
    private(set) var height = 0

    init?(lines: [NSRange], origins: [CGPoint], text: NSString, range: NSRange?, at: CGPoint, scale: CGFloat, smooth: Bool, limit: Int, side: Int,
          runs: (Int) -> [Run], style: (Run) -> Int, bounds: (Run, Range<Int>) -> CGRect) {
        func misses(_ characters: NSRange) -> Bool {
            guard let range, characters.length > 0 else { return false }
            return NSMaxRange(characters) <= range.location || characters.location >= NSMaxRange(range)
        }
        let pad = smooth ? 3 : 2
        for (line, characters) in lines.enumerated() where !misses(characters) {
            let origin = origins[line]
            for run in runs(line) where !misses(run.characterRange) {
                let runStyle = style(run)
                for cluster in LoomGlyphGroups(run.stringIndices, in: text) {
                    if let range, !NSLocationInRange(cluster.location, range) { continue }
                    let r = bounds(run, cluster.glyphs)
                    guard !r.isNull, r.width > 0, r.height > 0, r.width.isFinite, r.height.isFinite else { continue }
                    let pixels = InkPixelBox(x: InkPixelSpan(from: (at.x + origin.x + r.minX) * scale, to: (at.x + origin.x + r.maxX) * scale, pad: pad),
                                             y: InkPixelSpan(from: (at.y + origin.y - r.maxY) * scale, to: (at.y + origin.y - r.minY) * scale, pad: pad))
                    guard glyphs.count < limit else { return nil }
                    let frame = pixels.frame(scale: scale)
                    let x = at.x + origin.x + r.minX, y = at.y + origin.y - r.maxY
                    glyphs.append(LoomTextMorphLetter(unit: cluster.location, line: line, x: x, y: y, width: frame.width, height: frame.height, style: Int64(runStyle)))
                    let clip = CGRect(x: 0, y: 0, width: pixels.x.length, height: pixels.y.length)
                    clusters.append(Cluster(run: run, glyphs: cluster.glyphs, line: line, clip: frame, shift: CGPoint(x: pixels.x.start, y: pixels.y.start)))
                    cells.append(LoomTextMorphCell(frame: LoomControlRect(clip), contents: LoomControlRect()))
                }
            }
        }
        guard !cells.isEmpty else { return }
        let packing = loom_text_morph_edit(nil, 0, nil, 0, LoomTextMorphSize(), LoomTextMorphRequest(), &cells, cells.count, side)
        width = packing.atlas_width
        height = packing.atlas_height
        guard width > 0, height > 0 else { return nil }
        for i in cells.indices {
            let clip = cells[i].frame.tokenRect
            cells[i].frame = LoomControlRect(clusters[i].clip)
            clusters[i].clip = clip
            clusters[i].shift = CGPoint(x: clip.minX - clusters[i].shift.x, y: clip.minY - clusters[i].shift.y)
        }
    }
}
