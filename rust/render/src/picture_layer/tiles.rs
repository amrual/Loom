use super::PictureLayer;
use crate::{Frame, geometry::Edges};
use std::collections::{HashMap, VecDeque};

const WIDTH: f64 = 512.;
const HEIGHT: f64 = 256.;

struct Tile {
    bounds: Edges,
    stale: Option<Edges>,
    layer: PictureLayer,
    changed: bool,
    clear: bool,
}

#[derive(Default)]
pub struct Tiles {
    layers: HashMap<u64, Tile>,
    visible: VecDeque<u64>,
    retired: Vec<u64>,
    dirty: VecDeque<(Option<u64>, Frame)>,
    size: [f64; 2],
    scale: f64,
}

pub enum Action {
    Retire(u64),
    Paint(Frame, Frame),
    Show(u64, Frame, usize, usize, bool),
    Clear(u64),
}

fn device(bounds: Edges, scale: f64) -> Frame {
    let x = (bounds.left * scale).floor();
    let y = (bounds.top * scale).floor();
    Frame {
        x,
        y,
        width: (bounds.right * scale).ceil() - x,
        height: (bounds.bottom * scale).ceil() - y,
    }
}

fn logical(frame: Frame, scale: f64) -> Frame {
    Frame {
        x: frame.x / scale,
        y: frame.y / scale,
        width: frame.width / scale,
        height: frame.height / scale,
    }
}

impl Tiles {
    pub fn stale(&self) -> bool {
        self.layers.values().any(|t| t.stale.is_some())
    }

    pub fn invalidate(&mut self, frame: Option<Frame>) {
        for tile in self.layers.values_mut() {
            let part = frame.map_or(tile.bounds, |f| tile.bounds.intersect(Edges::frame(f)));
            if part.positive() {
                tile.stale = Some(tile.stale.map_or(part, |old| old.union(part)));
            }
        }
    }

    pub fn prepare(&mut self, size: [f64; 2], scale: f64, view: Option<Frame>) {
        self.visible.clear();
        self.dirty.clear();
        if size != self.size || self.scale != scale {
            self.retired.extend(self.layers.drain().map(|(id, _)| id));
            self.size = size;
            self.scale = scale;
        }
        let Some(view) = view else { return };
        let bounds = Edges {
            left: 0.,
            top: 0.,
            right: size[0],
            bottom: size[1],
        };
        let shown = bounds.intersect(Edges::frame(view));
        if !(scale > 0. && shown.positive() && shown.right < 1e9 && shown.bottom < 1e9) {
            return;
        }
        let w = shown.right - shown.left;
        let h = shown.bottom - shown.top;
        let near = Edges {
            left: shown.left - w,
            top: shown.top - h,
            right: shown.right + w,
            bottom: shown.bottom + h,
        };
        self.layers.retain(|&key, tile| {
            if tile.bounds.intersect(near).positive() {
                return true;
            }
            self.retired.push(key);
            false
        });
        let rows = (shown.top / HEIGHT) as u64..(shown.bottom / HEIGHT).ceil() as u64;
        let cols = (shown.left / WIDTH) as u64..(shown.right / WIDTH).ceil() as u64;
        if (rows.end - rows.start) * (cols.end - cols.start) > 16_384 {
            return;
        }
        let mut union: Option<Edges> = None;
        for row in rows {
            for col in cols.clone() {
                let id = (row << 32) | col;
                if let std::collections::hash_map::Entry::Vacant(slot) = self.layers.entry(id) {
                    let x = col as f64 * WIDTH;
                    let y = row as f64 * HEIGHT;
                    let bounds = bounds.intersect(Edges {
                        left: x,
                        top: y,
                        right: x + WIDTH,
                        bottom: y + HEIGHT,
                    });
                    let Ok(layer) = PictureLayer::covering(device(bounds, scale)) else {
                        continue;
                    };
                    slot.insert(Tile {
                        bounds,
                        stale: Some(bounds),
                        layer,
                        changed: false,
                        clear: true,
                    });
                }
                self.visible.push_back(id);
                if let Some(rect) = self.layers[&id].stale {
                    union = Some(union.map_or(rect, |r| r.union(rect)));
                }
            }
        }
        if let Some(stale) = union {
            let frame = device(stale, scale);
            if PictureLayer::dimensions(frame).is_ok() {
                self.dirty.push_back((None, frame));
            } else {
                self.dirty.extend(self.visible.iter().filter_map(|&id| {
                    self.layers[&id].stale.map(|r| (Some(id), device(r, scale)))
                }));
            }
        }
    }

    pub fn action(&mut self) -> Option<Action> {
        if let Some(id) = self.retired.pop() {
            return Some(Action::Retire(id));
        }
        if let Some((_, region)) = self.dirty.front() {
            return Some(Action::Paint(*region, logical(*region, self.scale)));
        }
        let id = self.visible.pop_front()?;
        let tile = self.layers.get_mut(&id)?;
        if tile.clear {
            return Some(Action::Clear(id));
        }
        let frame = device(tile.bounds, self.scale);
        let changed = std::mem::take(&mut tile.changed);
        Some(Action::Show(
            id,
            logical(frame, self.scale),
            frame.width as usize,
            frame.height as usize,
            changed,
        ))
    }

    pub fn painted(&mut self, canvas: Option<&PictureLayer>) {
        let Some((single, _)) = self.dirty.pop_front() else {
            return;
        };
        let Some(source) = canvas else { return };
        let mut take = |id: u64| {
            let Some(tile) = self.layers.get_mut(&id) else {
                return;
            };
            let pixels = tile.layer.ink().canvas_mut();
            let a = pixels.whole();
            let b = source.area();
            if a.columns.start >= b.columns.end
                || a.rows.start >= b.rows.end
                || b.columns.start >= a.columns.end
                || b.rows.start >= a.rows.end
            {
                return;
            }
            pixels.replace(b, source.0.canvas());
            tile.stale = None;
            tile.changed = true;
            tile.clear = pixels.is_clear();
        };
        if let Some(id) = single {
            take(id);
        } else {
            self.visible.iter().copied().for_each(take);
        }
    }

    pub fn read(&self, key: u64, out: &mut [u8]) -> bool {
        let Some(tile) = self.layers.get(&key) else {
            return false;
        };
        let bytes = tile.layer.bgra();
        if bytes.len() != out.len() {
            return false;
        }
        out.copy_from_slice(bytes);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture_layer::context::{Command, Mode, Shape};

    fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
        Frame {
            x,
            y,
            width,
            height,
        }
    }

    fn redraw(tiles: &mut Tiles, region: Frame, opaque: bool) {
        let Some(Action::Paint(device, dirty)) = tiles.action() else {
            panic!()
        };
        assert_eq!(dirty, region);
        let mut canvas = PictureLayer::covering(device).unwrap();
        if opaque {
            canvas.paint(Command::Draw(Mode::Fill, Shape::Rect(device)));
        }
        tiles.painted(Some(&canvas));
    }

    #[test]
    fn dirty_pixels_replace_the_previous_color_only_once() {
        let whole = frame(0., 0., 40., 40.);
        let inside = frame(4., 4., 6., 6.);
        for scale in [1., 2.] {
            let mut tiles = Tiles::default();
            let side = (40. * scale) as usize;
            let mut total = 0;
            for (area, color) in [(whole, [0., 0., 1., 1.]), (inside, [1., 0., 0., 1.])] {
                tiles.invalidate(Some(area));
                tiles.prepare([40., 40.], scale, Some(whole));
                let Some(Action::Paint(device, dirty)) = tiles.action() else {
                    panic!()
                };
                assert_eq!(dirty, area);
                total += (device.width * device.height) as usize;
                let mut canvas = PictureLayer::covering(device).unwrap();
                canvas.paint(Command::Fill(color));
                canvas.paint(Command::Draw(
                    Mode::Fill,
                    Shape::Rect(frame(0., 0., side as f64, side as f64)),
                ));
                tiles.painted(Some(&canvas));
                assert!(matches!(
                    tiles.action(),
                    Some(Action::Show(0, _, _, _, true))
                ));
                assert!(tiles.action().is_none());
                let expected = if area == whole { 1600. } else { 1636. };
                assert_eq!(total, (expected * scale * scale) as usize);
            }
            let mut bytes = vec![0; side * side * 4];
            assert!(tiles.read(0, &mut bytes));
            let pixel = |x: usize| {
                let at = (5 * side + x) * scale as usize * 4;
                &bytes[at..at + 4]
            };
            assert_eq!(pixel(5), [255, 0, 0, 255]);
            assert_eq!(pixel(12), [0, 0, 255, 255]);
            tiles.prepare([40., 40.], scale, Some(whole));
            assert!(matches!(
                tiles.action(),
                Some(Action::Show(0, _, _, _, false))
            ));
            assert!(tiles.action().is_none());
        }
    }

    #[test]
    fn small_changes_survive_reuse_and_repaint_only_the_dirty_pixels() {
        let mut tiles = Tiles::default();
        let view = frame(0., 0., 10., 10.);
        let prepare = |tiles: &mut Tiles| tiles.prepare([10., 10.], 2., Some(view));
        prepare(&mut tiles);
        redraw(&mut tiles, view, true);
        assert!(matches!(
            tiles.action(),
            Some(Action::Show(0, _, 20, 20, true))
        ));
        assert!(tiles.action().is_none());
        prepare(&mut tiles);
        assert!(matches!(
            tiles.action(),
            Some(Action::Show(0, _, 20, 20, false))
        ));
        tiles.invalidate(Some(frame(0., 0., 0., 6.)));
        assert!(!tiles.stale());
        tiles.invalidate(Some(frame(0.25, 0.5, 2., 1.)));
        assert!(tiles.stale());
        prepare(&mut tiles);
        redraw(&mut tiles, frame(0., 0.5, 2.5, 1.), false);
        assert!(!tiles.stale());
        let mut bytes = [0; 1600];
        assert!(tiles.read(0, &mut bytes));
        assert_eq!(
            [bytes[3], bytes[83], bytes[99], bytes[103], bytes[243]],
            [255, 0, 0, 255, 255]
        );
        tiles.invalidate(None);
        prepare(&mut tiles);
        redraw(&mut tiles, view, false);
        assert!(matches!(tiles.action(), Some(Action::Clear(0))));
        tiles.prepare([10., 10.], 1., None);
        assert!(matches!(tiles.action(), Some(Action::Retire(0))));
        assert!(tiles.action().is_none());
    }

    #[test]
    fn split_large_dirty_rectangles_and_retry_failed_paint() {
        let mut tiles = Tiles::default();
        let view = frame(0., 0., 8400., 1.);
        let prepare = |t: &mut Tiles| t.prepare([8400., 1.], 1., Some(view));
        prepare(&mut tiles);
        tiles.painted(None);
        for i in 1..17 {
            let x = 512. * i as f64;
            redraw(&mut tiles, frame(x, 0., 512f64.min(8400. - x), 1.), true);
        }
        assert!(tiles.stale());
        prepare(&mut tiles);
        redraw(&mut tiles, frame(0., 0., 512., 1.), true);
        assert!(!tiles.stale());
        for i in 0..17 {
            assert!(matches!(tiles.action(), Some(Action::Show(id,_,_,_,true)) if id==i));
        }
        assert!(tiles.action().is_none());
    }

    #[test]
    fn only_the_shown_tiles_of_a_tall_view_are_painted() {
        let mut tiles = Tiles::default();
        for (top, retired) in [(0., 0), (51_200., 4)] {
            tiles.prepare([600., 100_000.], 1., Some(frame(0., top, 600., 500.)));
            for _ in 0..retired {
                assert!(matches!(tiles.action(), Some(Action::Retire(_))));
            }
            redraw(&mut tiles, frame(0., top, 600., 512.), true);
            for y in [top, top + 256.] {
                for (x, width) in [(0., 512.), (512., 88.)] {
                    let place = frame(x, y, width, 256.);
                    assert!(
                        matches!(tiles.action(), Some(Action::Show(_, shown, ..)) if shown == place)
                    );
                }
            }
            assert!(tiles.action().is_none());
        }
    }

    #[test]
    fn a_stale_area_is_cut_to_the_view_at_every_scale() {
        let whole = frame(0., 0., 40., 40.);
        for scale in [1., 2.] {
            let mut tiles = Tiles::default();
            let prepare = |tiles: &mut Tiles| tiles.prepare([40., 40.], scale, Some(whole));
            prepare(&mut tiles);
            redraw(&mut tiles, whole, true);
            let nowhere = frame(f64::INFINITY, f64::INFINITY, 0., 0.);
            for missed in [Frame::default(), nowhere, frame(500., 500., 10., 10.)] {
                tiles.invalidate(Some(missed));
                assert!(!tiles.stale());
            }
            let inside = frame(4., 4., 6., 6.);
            for (area, painted) in [
                (inside, inside),
                (frame(-1e9, -1e9, 3e9, 3e9), whole),
                (
                    frame(-f64::MAX / 2., -f64::MAX / 2., f64::MAX, f64::MAX),
                    whole,
                ),
            ] {
                tiles.invalidate(Some(area));
                prepare(&mut tiles);
                redraw(&mut tiles, painted, true);
                assert!(!tiles.stale());
                let pixels = (40. * scale) as usize;
                assert!(
                    matches!(tiles.action(), Some(Action::Show(0, place, w, h, true)) if place == whole && [w, h] == [pixels; 2])
                );
            }
        }
    }
}
