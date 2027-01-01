import Foundation
import LoomCore
import LoomGeometry

enum Cubes {
    struct Face {
        let cube: LoomCubeState
        let index: Int
        let container: CGSize
        let offset: CGPoint
        var turn: Double

        init?(_ e: Element) {
            guard let face = LoomCubeGeometry.faceState(of: e) else { return nil }
            (cube, index, container) = (face.state, face.index, face.container.frame.size)
            offset = CGPoint(x: e.style.offsetX, y: e.style.offsetY)
            turn = Double(cube.progress)
        }

        private func transform(_ frame: CGRect) -> LoomTransform3D {
            LoomCubeGeometry.transform(state: cube, face: index, at: CGFloat(turn), around: cube.box ?? frame, in: cube.box ?? CGRect(origin: .zero, size: container))
        }

        func isTilted(_ frame: CGRect) -> Bool {
            let m = transform(frame.offsetBy(dx: offset.x, dy: offset.y))
            return m.m14 != 0 || m.m24 != 0 || m.m44 <= 0
        }

        func pose(_ frame: CGRect) -> Affine {
            let frame = frame.offsetBy(dx: offset.x, dy: offset.y)
            let turned = transform(frame)
            return Affine.translation(Double(frame.minX), Double(frame.minY)).then(Affine(flat: turned.flattened(around: CGPoint(x: frame.midX, y: frame.midY))))
        }
    }
}
