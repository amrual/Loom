use safer_ffi::prelude::derive_ReprC;
use super::{super::derived_from_file, HostPicture, still};
use loom_bridge::{PictureRect, VectorPlacement};
use loom_render::{
    Frame,
    geometry::Affine,
    placement::Placement,
    runtime::Size,
    text::{NamedPicture, PictureLook, PicturePlate, PictureSource, PlateCorner},
    vector::{VectorLimits, VectorPicture, fit},
};
use std::{cell::RefCell, collections::HashMap, path::PathBuf};

const LARGEST_SIDE: f64 = 4096.;
const LARGEST_AREA: f64 = 8_388_608.;
const ABSENT: u8 = 1;
const FAILED: u8 = 2;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VectorRequest {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub zoom: f64,
    pub side: f64,
    pub inset: f64,
    pub tint: u64,
    pub current: u32,
    pub color: u32,
    pub corner: u8,
    pub flip: bool,
    pub mirror: bool,
}

impl VectorRequest {
    pub(in super::super) fn derive(&mut self, source: &[u8]) -> Option<still::DerivedImage> {
        let plate = (self.side > 0.).then_some(PicturePlate {
            corner: match self.corner {
                2 => PlateCorner::Circle,
                1 => PlateCorner::Round,
                _ => PlateCorner::Square,
            },
            color: self.color,
            inset: self.inset,
            side: self.side,
        });
        let look = PictureLook {
            plate,
            tint: u32::try_from(self.tint).ok(),
            is_flipped: self.flip,
            is_mirrored: self.mirror,
            zoom: Some(self.zoom),
            ..PictureLook::default()
        };
        let asked = (Placement::default(), [self.width, self.height], self.scale, self.current);
        let painted = paint(source, look, asked, true)?;
        [self.width, self.height] = painted.natural;
        Some(painted.image)
    }
}

type Asked = (Placement, [f64; 2], f64, u32);

struct Painted {
    asked: Asked,
    image: still::DerivedImage,
    natural: [f64; 2],
}

struct Own {
    source: PictureSource,
    files: RefCell<HashMap<PathBuf, Option<(still::DerivedImage, [f64; 2])>>>,
    vectors: RefCell<HashMap<String, Painted>>,
}

impl Drop for Own {
    fn drop(&mut self) {
        for (image, _) in self.files.get_mut().drain().filter_map(|(_, file)| file) {
            still::loom_image_close_derived(image);
        }
        for (_, painted) in self.vectors.get_mut().drain() {
            still::loom_image_close_derived(painted.image);
        }
    }
}

thread_local! {
    static OWN: RefCell<Option<Own>> = const { RefCell::new(None) };
}

pub fn set_own(source: Option<PictureSource>) {
    let own = source.map(|source| Own { source, files: RefCell::default(), vectors: RefCell::default() });
    drop(OWN.replace(own));
}

pub(super) fn is_set() -> bool {
    OWN.with_borrow(Option::is_some)
}

pub(super) fn answer(name: &str, mode: &str, size: [f64; 2], scale: f64, current: u32) -> Option<HostPicture> {
    OWN.with_borrow(|own| {
        let own = own.as_ref()?;
        let missing = |miss| HostPicture { miss, ..HostPicture::default() };
        let sliced = Placement::parse(mode).filter(|mode| matches!(mode, Placement::Slice(_)) && size.iter().all(|side| *side > 0.));
        Some(match (own.source)(name) {
            None => missing(ABSENT),
            Some(NamedPicture::Waiting) => HostPicture::default(),
            Some(NamedPicture::File { path, scale }) => own.file(path, scale).unwrap_or(missing(FAILED)),
            Some(NamedPicture::Vector(source, look)) => own.vector(name, &source, look, (sliced.unwrap_or_default(), size, scale, current)).unwrap_or(missing(FAILED)),
        })
    })
}

impl Own {
    fn file(&self, path: PathBuf, scale: f64) -> Option<HostPicture> {
        let mut files = self.files.borrow_mut();
        let read = |path: &PathBuf| derived_from_file(path.to_str()?);
        let (image, [width, height]) = (*files.entry(path).or_insert_with_key(read))?;
        Some(HostPicture { id: image.id, width: width / scale, height: height / scale, ..HostPicture::default() })
    }

    fn vector(&self, name: &str, source: &[u8], look: PictureLook, asked: Asked) -> Option<HostPicture> {
        let mut vectors = self.vectors.borrow_mut();
        if vectors.get(name).is_none_or(|painted| painted.asked != asked) {
            let next = paint(source, look, asked, false)?;
            if let Some(old) = vectors.insert(name.to_owned(), next) {
                still::loom_image_close_derived(old.image);
            }
        }
        let painted = vectors.get(name)?;
        let made = still::copied(painted.image.id)?;
        let [width, height] = painted.natural;
        let has_tint = look.tint.is_some() || look.plate.is_some();
        let fallback_tint = look.tint.filter(|_| look.plate.is_none()).unwrap_or(0);
        Some(HostPicture { id: made.id, ticket: made.ticket, width, height, template: look.is_template, has_tint, fallback_tint, ..HostPicture::default() })
    }
}

fn paint(source: &[u8], look: PictureLook, asked: Asked, fit_before_rounding: bool) -> Option<Painted> {
    let (mode, size, scale, current) = asked;
    let picture = VectorPicture::decode(source, &VectorLimits::APP).ok()?;
    let own = [picture.width, picture.height].map(f64::from);
    let natural = look.plate.map_or(own.map(|side| side * look.zoom.unwrap_or(1.)), |plate| [plate.side; 2]);
    if !natural.iter().all(|side| side.is_finite() && *side > 0.) { return None; }
    let tint = look.plate.and(look.tint).map_or(u64::MAX, u64::from);
    if let Placement::Slice(_) = mode {
        let whole = Frame { width: natural[0] * scale, height: natural[1] * scale, ..Frame::default() };
        let (pixels, width) = slices(placement(&picture, look, whole, None), source, natural, tint, asked)?;
        let image = still::derived(std::borrow::Cow::Owned(pixels), width);
        return (image.id != 0).then_some(Painted { asked, image, natural: size });
    }
    let [w, h] = natural;
    let grows = if size == [0.; 2] { 1. } else { (size[0] / w).max(size[1] / h) };
    let factor = (grows * scale).min(LARGEST_SIDE / w.max(h)).min((LARGEST_AREA / (w * h)).sqrt());
    if !factor.is_finite() || factor <= 0. {
        return None;
    }
    let [width, height] = natural.map(|side| (side * factor).round().max(1.));
    let whole = Frame { width, height, ..Frame::default() };
    let intrinsic = fit_before_rounding.then_some(Frame { width: own[0], height: own[1], ..Frame::default() });
    let pixels = placement(&picture, look, whole, intrinsic)
        .paint_vector(width as usize, height as usize, current, tint, || Some(picture))?;
    let image = still::derived(std::borrow::Cow::Owned(pixels), width as u32);
    (image.id != 0).then_some(Painted { asked, image, natural })
}

fn slices(whole: VectorPlacement, source: &[u8], [w, h]: [f64; 2], tint: u64, (mode, size, scale, current): Asked) -> Option<(Vec<u8>, u32)> {
    let sides = size.map(|side| (side * scale).round().max(1.));
    if sides.iter().any(|side| !(side <= &LARGEST_SIDE)) || sides[0] * sides[1] > LARGEST_AREA {
        return None;
    }
    let [width, height] = sides.map(|side| side as usize);
    let mut pixels = vec![0; width * height * 4];
    let mut is_drawn = true;
    let frame = Frame { width: size[0], height: size[1], ..Frame::default() };
    let parts = mode.parts(Size { width: w, height: h }, frame, Affine::IDENTITY, scale, None, |target, image| {
        let across = [target.x, target.x + target.width].map(|x| ((x * scale).round() as usize).min(width));
        let down = [target.y, target.y + target.height].map(|y| ((y * scale).round() as usize).min(height));
        let [columns, rows] = [across, down].map(|[from, to]| to - from);
        if columns == 0 || rows == 0 {
            return;
        }
        let (kx, ky) = (image.width / w, image.height / h);
        let (x, y) = (image.x * scale - across[0] as f64, image.y * scale - down[0] as f64);
        let PictureRect { x: left, y: top, width: wide, height: high } = whole.plate;
        let part = VectorPlacement {
            sx: whole.sx * kx,
            sy: whole.sy * ky,
            tx: whole.tx * kx + x,
            ty: whole.ty * ky + y,
            plate: PictureRect { x: left * kx + x, y: top * ky + y, width: wide * kx, height: high * ky },
            ..whole
        };
        let Some(drawn) = part.vector(columns, rows, current, tint, source) else {
            is_drawn = false;
            return;
        };
        for (row, line) in drawn.chunks_exact(columns * 4).enumerate() {
            let start = ((down[0] + row) * width + across[0]) * 4;
            pixels[start..start + line.len()].copy_from_slice(line);
        }
    });
    (parts.is_ok() && is_drawn).then_some((pixels, width as u32))
}

fn placement(picture: &VectorPicture<'_>, look: PictureLook, whole: Frame, intrinsic: Option<Frame>) -> VectorPlacement {
    let mut placed = VectorPlacement::default();
    let mut frame = whole;
    if let Some(plate) = look.plate {
        let k = whole.width / plate.side;
        let inset = k * plate.inset;
        placed.plate = PictureRect { x: inset, y: inset, width: whole.width - 2. * inset, height: whole.height - 2. * inset };
        placed.radius = match plate.corner {
            PlateCorner::Square => 0.,
            PlateCorner::Round => k * 5.,
            PlateCorner::Circle => placed.plate.width / 2.,
        };
        placed.color = plate.color;
        let [width, height] = [picture.width, picture.height].map(|side| f64::from(side) * k);
        frame = Frame { x: (whole.width - width) / 2., y: (whole.height - height) / 2., width, height };
    }
    let inside = if let Some(size) = intrinsic {
        fit(picture, size).then(Affine {
            a: frame.width / size.width,
            d: frame.height / size.height,
            tx: frame.x,
            ty: frame.y,
            ..Affine::IDENTITY
        })
    } else {
        fit(picture, frame)
    };
    let turned = |is_turned, scale: f64, shift: f64, extent: f64| if is_turned { (-scale, extent - shift) } else { (scale, shift) };
    (placed.sx, placed.tx) = turned(look.is_mirrored, inside.a, inside.tx, whole.width);
    (placed.sy, placed.ty) = turned(look.is_flipped, inside.d, inside.ty, whole.height);
    placed
}
