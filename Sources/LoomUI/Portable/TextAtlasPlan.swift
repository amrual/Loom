import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

struct LoomTextAtlasPlan<Run: LoomClusteredRun> {
    struct Cluster {
        let run: Run
        let glyphs: Range<Int>
        let line: Int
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
        for (line, characters) in lines.enumerated() where !misses(characters) {
            let origin = origins[line]
            for run in runs(line) where !misses(run.characterRange) {
                let runStyle = style(run)
                for cluster in LoomGlyphGroups(run.stringIndices, in: text) {
                    if let range, !NSLocationInRange(cluster.location, range) { continue }
                    let r = bounds(run, cluster.glyphs)
                    guard !r.isNull, r.width > 0, r.height > 0, r.width.isFinite, r.height.isFinite else { continue }
                    guard glyphs.count < limit else { return nil }
                    var cell = LoomTextMorphCell()
                    cell.frame = LoomControlRect(r)
                    cell.shift_x = at.x + origin.x
                    cell.shift_y = at.y + origin.y
                    cells.append(cell)
                    glyphs.append(LoomTextMorphLetter(unit: cluster.location, line: line, x: cell.shift_x + r.minX, y: cell.shift_y - r.maxY, width: 0, height: 0, style: Int64(runStyle)))
                    clusters.append(Cluster(run: run, glyphs: cluster.glyphs, line: line))
                }
            }
        }
        guard !cells.isEmpty else { return }
        let packing = loom_text_morph_edit(nil, 0, nil, 0, LoomTextMorphSize(), LoomTextMorphRequest(), &cells, cells.count, side, scale, smooth)
        width = packing.atlas_width
        height = packing.atlas_height
        guard width > 0, height > 0 else { return nil }
        for i in cells.indices {
            glyphs[i].width = cells[i].frame.width
            glyphs[i].height = cells[i].frame.height
        }
    }
}
