import Foundation

struct InkPixelSpan: Equatable {
    let start: Int
    let end: Int
    var length: Int { end - start }

    init(from low: CGFloat, to high: CGFloat, pad: Int) {
        start = Int(low.rounded(.down)) - pad
        end = Int(high.rounded(.up)) + pad
    }

    func margin(in side: Int) -> Int? {
        let margin = max(0, min(start, side - end))
        return side - 2 * margin > 0 ? margin : nil
    }
}

struct InkPixelBox: Equatable {
    let x: InkPixelSpan
    let y: InkPixelSpan

    func margins(width: Int, height: Int) -> (x: Int, y: Int)? {
        guard let x = x.margin(in: width), let y = y.margin(in: height), x > 0 || y > 0 else { return nil }
        return (x, y)
    }

    func frame(scale: CGFloat) -> CGRect {
        CGRect(x: CGFloat(x.start) / scale, y: CGFloat(y.start) / scale, width: CGFloat(x.length) / scale, height: CGFloat(y.length) / scale)
    }
}
