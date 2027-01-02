import Foundation

public enum LoomVariableBlurMask {
    public enum Fade: Equatable {
        case bottom
        case top
    }

    public struct GradientStop: Equatable {
        public let location: CGFloat
        public let alpha: CGFloat
    }

    public static let gradientStops: [GradientStop] = zip(
        [0, 6, 17, 25, 31, 35, 38, 41, 44, 46, 49, 52, 55, 58, 60, 61, 63, 65, 67, 68, 70, 71, 73, 74, 75, 77, 78, 79, 81, 82, 83, 84, 85, 86, 87, 88, 90, 92, 94, 96, 98, 100, 102, 104, 106, 108, 109, 111, 113, 114, 116, 118, 120, 122, 124, 126, 128, 130, 131, 133, 135, 136, 138, 140, 142, 143, 145, 147, 149, 151, 153, 155, 157, 159, 161, 163, 165, 167, 169, 172, 174, 177, 180, 184, 189, 194, 200, 209, 227, 287],
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 37, 39, 41, 43, 45, 48, 50, 52, 55, 57, 59, 62, 64, 66, 69, 72, 75, 78, 81, 84, 87, 90, 92, 95, 98, 100, 103, 106, 109, 111, 114, 117, 120, 123, 126, 129, 132, 135, 138, 141, 144, 147, 150, 154, 157, 161, 165, 170, 175, 180, 186, 193, 204, 216]
    ).map { GradientStop(location: CGFloat($0) / 287, alpha: 1 - CGFloat($1) / 216) }

    public struct Layout: Equatable {
        public let gradientFrame: CGRect
        public let solidFrame: CGRect
        public let gradientStart: CGPoint
        public let gradientEnd: CGPoint
    }

    public static func layout(size: CGSize, height: CGFloat, edgeSize: CGFloat, fade: Fade) -> Layout {
        let h = min(size.height, max(0, edgeSize * (size.height / max(1, height)))), inverted = fade == .top
        let gradientFrame = CGRect(x: 0, y: inverted ? 0 : size.height - h, width: size.width, height: h)
        let solidFrame = CGRect(x: 0, y: inverted ? h : 0, width: size.width, height: size.height - h)
        return Layout(gradientFrame: gradientFrame, solidFrame: solidFrame,
                      gradientStart: CGPoint(x: 0, y: inverted ? gradientFrame.maxY : gradientFrame.minY),
                      gradientEnd: CGPoint(x: 0, y: inverted ? gradientFrame.minY : gradientFrame.maxY))
    }
}
