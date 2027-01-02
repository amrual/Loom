use crate::find_text::{Mark, block_corners};
use crate::scroll::ControlRect;
use loom_pixels::Page;

fn inside(x: f64, y: f64, rects: &[ControlRect], corners: &[Mark]) -> bool {
    let mut covered = rects.iter().any(|r| x >= r.x && y >= r.y && x < r.x + r.width && y < r.y + r.height);
    for corner in corners {
        let ControlRect { x: left, y: top, width: cx, height: cy } = corner.rect;
        let inner = corner.kind & 4 != 0;
        if x >= left.min(cx) && y >= top.min(cy) && x < left.max(cx) && y < top.max(cy) {
            covered = inner;
        }
        let dx = (x - cx).abs();
        let dy = (y - cy).abs();
        if dx < corner.radius && dy < corner.radius && dx.hypot(dy) < corner.radius {
            covered = !inner;
        }
    }
    covered
}

pub(super) fn paint(page: &Page, parameters: &[f64], pixels: &mut [u8]) -> Option<()> {
    let &[ox, oy, scale, outer, inner, flipped, red, green, blue, alpha, ref lines @ ..] = parameters else {
        return None;
    };
    let (lines, rest) = lines.as_chunks::<4>();
    if page.width > 8192
        || page.height > 8192
        || !rest.is_empty()
        || lines.is_empty()
        || lines.len() > 1_048_576
        || !parameters.iter().all(|n| n.is_finite())
        || scale <= 0.
        || !matches!(flipped, 0. | 1.)
    {
        return None;
    }
    let rects: Vec<_> = lines.iter().map(|&[x, y, width, height]| ControlRect { x, y, width, height }).collect();
    let corners = block_corners(&rects, outer, inner);
    let mut coverage = vec![0.; page.width];
    for y in 0..page.height {
        coverage.fill(0.);
        let fy = y as f64;
        for rect in &rects {
            let top = (rect.y - oy) * scale;
            let bottom = top + rect.height * scale;
            let h = bottom.min(fy + 1.) - top.max(fy);
            if h <= 0. {
                continue;
            }
            let left = (rect.x - ox) * scale;
            let right = left + rect.width * scale;
            for x in left as usize..(right.ceil() as usize).min(page.width) {
                let fx = x as f64;
                let w = right.min(fx + 1.) - left.max(fx);
                coverage[x] = f64::min(1., coverage[x] + w.max(0.) * h);
            }
        }
        for corner in &corners {
            let r = corner.rect;
            let top = r.y.min(r.height) - oy;
            let bottom = top + (r.y - r.height).abs();
            if fy + 1. <= top * scale || fy >= bottom * scale {
                continue;
            }
            let left = r.x.min(r.width) - ox;
            let right = left + (r.x - r.width).abs();
            for x in (left * scale) as usize..((right * scale).ceil() as usize).min(page.width) {
                let mut hits = 0;
                for dy in [0.125, 0.375, 0.625, 0.875] {
                    for dx in [0.125, 0.375, 0.625, 0.875] {
                        hits += u8::from(inside(
                            ox + (x as f64 + dx) / scale,
                            oy + (fy + dy) / scale,
                            &rects,
                            &corners,
                        ));
                    }
                }
                coverage[x] = f64::from(hits) / 16.;
            }
        }
        let row = if flipped == 1. { y } else { page.height - y - 1 };
        let at = row * page.bytes_per_row;
        let output = &mut pixels[at..at + page.width * 4];
        for (pixel, &part) in output.as_chunks_mut::<4>().0.iter_mut().zip(&coverage) {
            let a = part * alpha;
            *pixel = [blue, green, red, 1.].map(|c| ((c * a).clamp(0., 1.) * 255.).round() as u8);
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outer_discs_and_inner_notches_use_one_premultiplied_fill() {
        let mut page = Page { width: 80, height: 40, bytes_per_row: 324, is_opaque: false };
        let mut pixels = vec![37; page.bytes_per_row * page.height];
        let mut params = vec![10., 20., 2., 8., 4., 1., 1., 0., 0., 1., 10., 20., 40., 20.];
        paint(&page, &params, &mut pixels).unwrap();
        let alpha = |x: usize, y: usize| pixels[y * 324 + 4 * x + 3];
        assert_eq!([alpha(0, 0), alpha(79, 39), alpha(0, 20), alpha(40, 20)], [0, 0, 255, 255]);
        assert_eq!(&pixels[20 * 324 + 160..20 * 324 + 164], &[0, 0, 255, 255]);
        assert!(pixels.chunks_exact(324).all(|row| row[320..] == [37; 4]));
        let area: f64 = (0..16).flat_map(|y| (0..16).map(move |x| f64::from(alpha(x, y)) / 255.)).sum();
        assert!((area - 64. * std::f64::consts::PI).abs() < 2.);
        page.width = 40;
        page.bytes_per_row = 160;
        params = vec![0., 0., 1., 6., 4., 1., 1., 0., 0., 0.5, 0., 0., 20., 20., 0., 20., 40., 20.];
        paint(&page, &params, &mut pixels).unwrap();
        assert_eq!(pixels[20 * 160 + 43], 128);
        assert!(pixels[19 * 160 + 83] > 60);
        assert_eq!(pixels[10 * 160 + 123], 0);
        let before = pixels.clone();
        params[5] = 0.;
        paint(&page, &params, &mut pixels).unwrap();
        assert!(pixels.chunks_exact(160).take(40).eq(before[..6400].chunks_exact(160).rev()));
        assert!(paint(&page, &params[..10], &mut pixels).is_none());
        assert!(paint(&page, &params[..17], &mut pixels).is_none());
        params[2] = f64::INFINITY;
        assert!(paint(&page, &params, &mut pixels).is_none());
    }

    #[test]
    fn left_aligned_block_stays_flush_and_right_aligned_block_gets_bottom_left_fillet() {
        let page = Page { width: 80, height: 40, bytes_per_row: 320, is_opaque: false };
        let mut pixels = vec![0; page.bytes_per_row * page.height];
        let alpha = |pixels: &[u8], x: usize, y: usize| pixels[y * 320 + 4 * x + 3];

        let left_aligned = [0., 0., 1., 6., 4., 1., 1., 0., 0., 1., 10., 0., 20., 20., 10., 16., 60., 20.];
        paint(&page, &left_aligned, &mut pixels).unwrap();
        assert_eq!(alpha(&pixels, 9, 15), 0);

        let right_aligned = [0., 0., 1., 6., 4., 1., 1., 0., 0., 1., 20., 0., 40., 20., 0., 16., 60., 20.];
        paint(&page, &right_aligned, &mut pixels).unwrap();
        assert!(alpha(&pixels, 19, 15) > 0);
    }
}
