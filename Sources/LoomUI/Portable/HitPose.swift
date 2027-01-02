import Foundation
import LoomCore
import LoomGeometry

extension CGRect {
    func inset(by p: Insets) -> CGRect {
        CGRect(x: minX + p.leading, y: minY + p.top, width: max(0, width - p.horizontal), height: max(0, height - p.vertical))
    }
}

protocol LoomHitPoseHost {
    static func localPose(_ e: Element) -> LoomTransform3D?
    static func isPosed(_ e: Element) -> Bool
    static func escapesFrame(_ e: Element) -> Bool
    func pluginPose(_ e: Element) -> LoomTransform3D?
}

extension LoomHitPoseHost {
    static func isPosed(_ e: Element) -> Bool { e.hitFlags & hitPosed != 0 }
    static var hitPosed: UInt8 { 1 }
    static var hitEscapes: UInt8 { 2 }
    static var hitMovedChild: UInt8 { 4 }
    static var hitPosedBelow: UInt8 { 8 }

    static func poseCenter(_ e: Element) -> CGPoint {
        let box = e.insetsLayer && !e.style.flipsForRightToLeft ? e.frame.inset(by: e.style.padding) : e.frame
        let anchor = e.style.transformAnchor
        return CGPoint(x: box.minX + box.width * anchor.x, y: box.minY + box.height * anchor.y)
    }

    func pluginPose(_ e: Element) -> LoomTransform3D? { nil }

    func drawnPose(_ e: Element) -> CGAffineTransform? {
        guard let t = pluginPose(e), t.m14 == 0, t.m24 == 0, t.m44 == 1 else { return Self.pose(e) }
        return Self.affine(t, about: CGPoint(x: e.frame.midX, y: e.frame.midY))
    }

    @inline(__always) static func isTranslation(_ t: LoomTransform3D) -> Bool {
        t.m11 == 1 && t.m12 == 0 && t.m21 == 0 && t.m22 == 1 && t.m14 == 0 && t.m24 == 0 && t.m44 == 1
    }

    static func unpose(_ e: Element, _ p: CGPoint) -> CGPoint? {
        guard let t = localPose(e) else { return p }
        if isTranslation(t) { return CGPoint(x: p.x - t.m41, y: p.y - t.m42) }
        return localPoint(p, t, about: poseCenter(e))
    }

    private static func localPoint(_ p: CGPoint, _ t: LoomTransform3D, about center: CGPoint) -> CGPoint? {
        let sx = p.x - center.x, sy = p.y - center.y
        let affine = t.m14 == 0 && t.m24 == 0 && t.m44 == 1
        let xx = affine ? t.m11 : t.m11 - sx * t.m14
        let yx = affine ? t.m21 : t.m21 - sx * t.m24
        let xy = affine ? t.m12 : t.m12 - sy * t.m14
        let yy = affine ? t.m22 : t.m22 - sy * t.m24
        let det = xx * yy - yx * xy
        guard det != 0, det.isFinite else { return nil }
        let vx = sx * t.m44 - t.m41, vy = sy * t.m44 - t.m42
        let x = (vx * yy - yx * vy) / det
        let y = (xx * vy - vx * xy) / det
        let point = CGPoint(x: center.x + x, y: center.y + y)
        if affine { return point.x.isFinite && point.y.isFinite ? point : nil }
        guard x.isFinite, y.isFinite, x * t.m14 + y * t.m24 + t.m44 > 0 else { return nil }
        return point.x != -CGFloat.greatestFiniteMagnitude ? point : nil
    }

    static func pose(_ e: Element) -> CGAffineTransform? {
        guard isPosed(e), let t = localPose(e) else { return nil }
        return affine(t, about: poseCenter(e))
    }

    static func affine(_ t: LoomTransform3D, about c: CGPoint) -> CGAffineTransform {
        if isTranslation(t) { return CGAffineTransform(translationX: t.m41, y: t.m42) }
        let m = CGAffineTransform(a: t.m11, b: t.m12, c: t.m21, d: t.m22, tx: t.m41, ty: t.m42)
        return CGAffineTransform(translationX: -c.x, y: -c.y).concatenating(m).concatenating(CGAffineTransform(translationX: c.x, y: c.y))
    }

    static func notePose(_ e: Element, _ posed: Bool) {
        if posed {
            if e.hitFlags & hitPosed == 0 {
                e.hitFlags |= hitPosed
                e.layoutParent?.hitFlags |= hitMovedChild
                var x: Element? = e
                while let a = x, a.hitFlags & hitPosedBelow == 0 {
                    a.hitFlags |= hitPosedBelow
                    x = a.parent
                }
            }
            noteEscape(e)
        } else if e.hitFlags & hitPosed != 0 {
            e.hitFlags &= ~hitPosed
        }
    }

    static func noteEscape(_ e: Element) {
        guard let t = pose(e) else { return }
        var r = e.frame.applying(t)
        guard !r.isEmpty else { return }
        var x = e.layoutParent
        while let a = x {
            x = a.layoutParent
            if CGRect(origin: .zero, size: a.frame.size).contains(r) || a.kind.isScroll || a.style.clip { return }
            if a.hitFlags & hitEscapes == 0 {
                a.hitFlags |= hitEscapes
                x?.hitFlags |= hitMovedChild
            }
            r = r.offsetBy(dx: a.frame.minX, dy: a.frame.minY)
            if let t = pose(a) { r = r.applying(t) }
        }
    }

    @inline(__always) static func escapesFrame(_ e: Element) -> Bool {
        e.hitFlags & hitEscapes != 0 && !e.kind.isScroll && !e.style.clip
    }

    func drawnFrameInRoot(_ e: Element) -> CGRect {
        e.frameInRoot(from: drawnPose(e).map(e.frame.applying) ?? e.frame, pose: drawnPose)
    }

    func unposedFrameInRoot(_ e: Element) -> CGRect {
        var known = [ObjectIdentifier: [Value]]()
        #if LOOM_PORTABLE
        if e.kind != .media, let view = self as? LoomView, let page = view.presentedPage, let path = view.runtime.pagePath(to: e, &known),
           let frame = page.readFrame([.string("frame"), .list(path)]) { return view.viewRect(fromProjection: frame) }
        #endif
        return e.frameInRoot(from: e.kind == .media ? e.frame.inset(by: e.style.padding) : e.frame)
    }

    func drawnPoint(_ p: CGPoint, in e: Element) -> CGPoint? {
        var local = p
        if let parent = e.layoutParent {
            guard let point = drawnPoint(p, in: parent) else { return nil }
            local = parent.kind.isScroll ? CGPoint(x: point.x + parent.scrollOffset.x, y: point.y + parent.scrollOffset.y) : point
        }
        if e.kind.isTransparent { return local }
        guard let q = e.hitFlags & Self.hitPosed != 0 ? Self.unpose(e, local) : local else { return nil }
        return CGPoint(x: q.x - e.frame.minX, y: q.y - e.frame.minY)
    }

    func drawnContains(_ e: Element, _ p: CGPoint) -> Bool {
        guard let q = drawnPoint(p, in: e) else { return false }
        return CGRect(origin: .zero, size: e.frame.size).contains(q)
    }
}
