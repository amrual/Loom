#![forbid(unsafe_code)]

use super::{
    media::{
        self,
        named_pictures::{HostPicture, loom_host_page_image_source},
        tests::{exclusive, fixture, wait_until},
    },
    window::{self, LoomKeptPicture},
};
use loom_compiler::{Options, Trust, libraries::Libraries};
use loom_render::Kind;
use loom_runtime::session::Instance;
use safer_ffi::prelude::char_p;
use std::{
    cell::RefCell,
    collections::HashSet,
    ffi::CString,
    ops::Range,
    sync::atomic::{AtomicU32, Ordering},
};

const APP: u32 = 2;
const DAY_BG: u32 = 0xffff_ffff;
const NIGHT_BG: u32 = 0x1c1c_1eff;
const HELD: i64 = 4096 | 16 | 262144;

static CAPTURE_SEQ: AtomicU32 = AtomicU32::new(1);

const LEAF_SVG: &str = r##"<svg width="24" height="24" viewBox="0 0 24 24"><linearGradient id="g"><stop stop-color="#00aa44"/><stop offset="1" stop-color="#0044aa"/></linearGradient><path d="M12 2C18 6 22 10 20 20C10 22 4 16 2 6L7 9Z" fill="url(#g)"/><path d="M3 21L21 3" stroke="currentColor" stroke-width="2" stroke-dasharray="4 3"/></svg>"##;

const THEME_COLORS: &[(&str, u32, u32)] = &[
    ("text", 0x0000_00ff, 0xffff_ffff),
    ("secondary", 0x8e8e_93ff, 0x8e8e_93ff),
    ("muted", 0x6e6e_73ff, 0x9898_9dff),
    ("accent", 0x2481_ccff, 0x3e88_f7ff),
    ("accentText", 0xffff_ffff, 0xffff_ffff),
    ("background", 0xffff_ffff, 0x1c1c_1eff),
    ("groupedBackground", 0xf4f4_f5ff, 0x1c1c_1eff),
    ("surface", 0xf4f4_f5ff, 0x2c2c_2eff),
    ("card", 0xffff_ffff, 0x2424_26ff),
    ("separator", 0xe3e3_e8ff, 0x3a3a_3cff),
    ("red", 0xff3b_30ff, 0xff45_3aff),
    ("green", 0x34c7_59ff, 0x30d1_58ff),
    ("orange", 0xff95_00ff, 0xff9f_0aff),
    ("blue", 0x007a_ffff, 0x0a84_ffff),
    ("yellow", 0xffcc_00ff, 0xffd6_0aff),
    ("purple", 0xaf52_deff, 0xbf5a_f2ff),
    ("pink", 0xff2d_55ff, 0xff37_5fff),
    ("gray", 0x8e8e_93ff, 0x8e8e_93ff),
    ("teal", 0x30b0_c7ff, 0x40c8_e0ff),
    ("indigo", 0x5856_d6ff, 0x5e5c_e6ff),
    ("white", 0xffff_ffff, 0xffff_ffff),
    ("black", 0x0000_00ff, 0x0000_00ff),
    ("clear", 0x0000_0000, 0x0000_0000),
    ("track", 0xe5e5_eaff, 0x3a3a_3cff),
    ("overlay", 0x0000_0066, 0x0000_0099),
    ("highlight", 0xf0f0_f3ff, 0x3232_36ff),
    ("grayIcon", 0x9e9e_a3ff, 0x7d7d_82ff),
    ("buttonHover", 0xf0f0_f3ff, 0x3232_36ff),
    ("divider", 0xffff_ffff, 0x1c1c_1eff),
    ("shadowLine", 0xe3e3_e8ff, 0x3a3a_3cff),
];

fn int(n: i64) -> Vec<u8> {
    [&[3][..], &n.to_le_bytes()].concat()
}

fn num(n: f64) -> Vec<u8> {
    [&[4][..], &n.to_le_bytes()].concat()
}

fn flag(on: bool) -> Vec<u8> {
    vec![1 + u8::from(on)]
}

fn text(s: &str) -> Vec<u8> {
    [&[5][..], &(s.len() as u32).to_le_bytes(), s.as_bytes()].concat()
}

fn list(items: &[Vec<u8>]) -> Vec<u8> {
    [&[6][..], &(items.len() as u32).to_le_bytes(), &items.concat()].concat()
}

fn record(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(7);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (k, v) in entries {
        out.extend_from_slice(&(k.len() as u32).to_le_bytes());
        out.extend_from_slice(k.as_bytes());
        out.extend_from_slice(v);
    }
    out
}

fn rgba_list(packed: u32) -> Vec<u8> {
    let parts = [
        f64::from((packed >> 24) & 255) / 255.,
        f64::from((packed >> 16) & 255) / 255.,
        f64::from((packed >> 8) & 255) / 255.,
        f64::from(packed & 255) / 255.,
    ];
    list(&parts.map(num))
}

fn theme_palette(dark: bool, extra: &[(&str, [f64; 4])]) -> Vec<u8> {
    let mut entries: Vec<(&str, Vec<u8>)> = THEME_COLORS
        .iter()
        .map(|&(name, day, night)| (name, rgba_list(if dark { night } else { day })))
        .collect();
    for &(name, parts) in extra {
        let encoded = list(&parts.map(num));
        if let Some(slot) = entries.iter_mut().find(|(k, _)| *k == name) {
            slot.1 = encoded;
        } else {
            entries.push((name, encoded));
        }
    }
    record(&entries)
}

fn read_answer(answer: loom_bridge::LoomBridgeAnswer) -> Vec<u8> {
    assert_eq!((answer.state, answer.reason), (0, 0));
    let bytes = loom_bridge::find::<Vec<u8>>(answer.id).unwrap().to_vec();
    loom_bridge::loom_bridge_free(answer.id);
    bytes
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        if self.0.len() < count {
            return None;
        }
        let (head, rest) = self.0.split_at(count);
        self.0 = rest;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn u16_le(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn count(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }

    fn whole(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn number(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn string(&mut self) -> Option<&'a str> {
        let len = self.count()?;
        std::str::from_utf8(self.take(len)?).ok()
    }

    fn skip_value(&mut self) -> Option<()> {
        match self.byte()? {
            0 | 1 | 2 => Some(()),
            3 | 4 => {
                self.take(8)?;
                Some(())
            }
            5 => {
                let len = self.count()?;
                self.take(len)?;
                Some(())
            }
            6 => {
                let len = self.count()?;
                for _ in 0..len {
                    self.skip_value()?;
                }
                Some(())
            }
            7 => {
                let len = self.count()?;
                for _ in 0..len {
                    let klen = self.count()?;
                    self.take(klen)?;
                    self.skip_value()?;
                }
                Some(())
            }
            8 => {
                let tlen = self.count()?;
                self.take(tlen)?;
                self.byte()?;
                let runs = self.count()?;
                for _ in 0..runs {
                    self.take(8)?;
                    self.skip_value()?;
                }
                Some(())
            }
            _ => None,
        }
    }

    fn read_spans_text(&mut self, out: &mut String) -> Option<()> {
        match self.byte()? {
            5 => {
                out.push_str(self.string()?);
                Some(())
            }
            6 => {
                let len = self.count()?;
                for _ in 0..len {
                    self.read_spans_text(out)?;
                }
                Some(())
            }
            7 => {
                let len = self.count()?;
                for _ in 0..len {
                    let key = self.string()?;
                    if key == "text" {
                        if self.byte()? == 5 {
                            out.push_str(self.string()?);
                        }
                    } else {
                        self.skip_value()?;
                    }
                }
                Some(())
            }
            8 => {
                out.push_str(self.string()?);
                self.byte()?;
                let runs = self.count()?;
                for _ in 0..runs {
                    self.take(8)?;
                    self.skip_value()?;
                }
                Some(())
            }
            0 | 1 | 2 => Some(()),
            3 | 4 => {
                self.take(8)?;
                Some(())
            }
            _ => None,
        }
    }
}

fn measure_text(question: &[u8]) -> [f64; 2] {
    let mut r = Reader(question);
    let proposed_w = r.number().unwrap_or(0.);
    let _proposed_h = r.number().unwrap_or(0.);
    let mut content = String::new();
    let mut font_size = 13.0f64;
    while !r.0.is_empty() {
        let Some(_kind) = r.byte() else { break };
        let Some(props) = r.count() else { break };
        for _ in 0..props {
            let Some(key) = r.u16_le() else { break };
            if key == 0 {
                if r.byte() == Some(5)
                    && let Some(s) = r.string()
                {
                    content.clear();
                    content.push_str(s);
                }
            } else if key == 125 {
                let mut collected = String::new();
                if r.read_spans_text(&mut collected).is_some() && !collected.is_empty() {
                    content = collected;
                }
            } else if key == 25 {
                match r.byte() {
                    Some(3) => {
                        if let Some(n) = r.whole() {
                            font_size = n as f64;
                        }
                    }
                    Some(4) => {
                        if let Some(n) = r.number() {
                            font_size = n;
                        }
                    }
                    _ => {}
                }
            } else if r.skip_value().is_none() {
                break;
            }
        }
    }
    let char_w = font_size * 0.6;
    let line_h = (font_size * 1.2).ceil().max(12.);
    let chars = content.chars().count().max(1) as f64;
    let natural_w = (chars * char_w).ceil();
    if proposed_w.is_finite() && proposed_w > 0. && natural_w > proposed_w {
        let lines = (natural_w / proposed_w).ceil().max(1.);
        [proposed_w, lines * line_h]
    } else {
        [natural_w, line_h]
    }
}

extern "C" fn measure_callback(_: u64, kind: u32, request: u64, length: usize) {
    let mut question = vec![0u8; length];
    if length > 0 {
        assert!(loom_bridge::loom_bridge_read(request, question.as_mut_ptr(), length));
    }
    match kind {
        0 | 22 => {
            let [w, h] = measure_text(&question);
            let size = [b"LPI1".to_vec(), list(&[num(w), num(h)])].concat();
            assert!(loom_bridge::loom_page_answer(request, size.as_ptr(), size.len()));
        }
        1 => {
            let size = [b"LPI1".to_vec(), list(&[num(24.), num(24.)])].concat();
            assert!(loom_bridge::loom_page_answer(request, size.as_ptr(), size.len()));
        }
        13 => {
            let mut r = Reader(&question);
            let name = r.string().unwrap_or("");
            if matches!(name, "leaf" | "late" | "moving" | "hosted" | "star.fill" | "icon") {
                let size = [b"LPI1".to_vec(), list(&[num(24.), num(24.)])].concat();
                assert!(loom_bridge::loom_page_answer(request, size.as_ptr(), size.len()));
            }
        }
        15 => {
            let mut r = Reader(&question);
            let name = r.string().unwrap_or("");
            let ok = [u8::from(name == "star.fill")];
            assert!(loom_bridge::loom_page_answer(request, ok.as_ptr(), ok.len()));
        }
        _ => {}
    }
}

#[derive(Clone, Copy, Default)]
enum ActiveImage {
    #[default]
    Absent,
    Leaf,
    LateLoading,
    LateReady,
    Moving,
    Hosted,
}

#[derive(Default)]
struct ImageBank {
    active: ActiveImage,
    late: u32,
    moving: u32,
    hosted: u32,
}

thread_local! {
    static IMAGES: RefCell<ImageBank> = RefCell::new(ImageBank::default());
}

struct ResetImages;

impl Drop for ResetImages {
    fn drop(&mut self) {
        loom_host_page_image_source(None);
        IMAGES.with_borrow_mut(|bank| {
            bank.active = ActiveImage::Absent;
            if bank.late != 0 {
                media::loom_image_close(bank.late);
                bank.late = 0;
            }
            if bank.moving != 0 {
                media::loom_image_close(bank.moving);
                bank.moving = 0;
            }
            if bank.hosted != 0 {
                media::loom_image_close(bank.hosted);
                bank.hosted = 0;
            }
        });
    }
}

fn open_fixture_image(name: &str, decode: bool) -> u32 {
    let path = CString::new(fixture(name)).unwrap();
    let id = media::loom_image_open(path.as_c_str().into());
    assert_ne!(id, 0);
    wait_until(|| media::loom_image_state(id) != 0);
    if decode {
        let w = media::loom_image_width(id);
        let h = media::loom_image_height(id);
        assert!(w > 0 && h > 0);
        let mut buf = vec![0u8; (w * h * 4) as usize];
        wait_until(|| media::loom_image_read(id, (&mut buf[..]).into()));
    }
    id
}

fn render_leaf(width: f64, height: f64, scale: f64, current: u32) -> HostPicture {
    let natural = 24.0;
    let factor = if width == 0. && height == 0. {
        scale
    } else {
        (width / natural).max(height / natural) * scale
    };
    let side = (natural * factor).round().max(1.) as u32;
    let hex = format!("#{:02x}{:02x}{:02x}", (current >> 24) & 255, (current >> 16) & 255, (current >> 8) & 255);
    let svg = LEAF_SVG.replace("currentColor", &hex);
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(side, side).unwrap();
    let sx = side as f32 / tree.size().width();
    let sy = side as f32 / tree.size().height();
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(sx, sy), &mut pixmap.as_mut());
    let mut bgra = pixmap.data().to_vec();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let made = media::loom_image_derive(bgra.as_slice().into(), side, None);
    if made.id == 0 {
        return HostPicture { miss: 2, ..Default::default() };
    }
    HostPicture {
        id: made.id,
        width: natural,
        height: natural,
        ticket: made.ticket,
        ..Default::default()
    }
}

extern "C" fn resolve_image(
    _: char_p::Raw,
    _: char_p::Raw,
    width: f64,
    height: f64,
    scale: f64,
    current: u32,
    _: u64,
) -> HostPicture {
    if scale == 0. {
        return HostPicture::default();
    }
    let active = IMAGES.with_borrow(|bank| bank.active);
    match active {
        ActiveImage::Absent => HostPicture { miss: 1, ..Default::default() },
        ActiveImage::Leaf => render_leaf(width, height, scale, current),
        ActiveImage::LateLoading => HostPicture::default(),
        ActiveImage::LateReady => IMAGES.with_borrow(|bank| {
            HostPicture { id: bank.late, scale: 1., borrowed: true, ..Default::default() }
        }),
        ActiveImage::Moving => IMAGES.with_borrow(|bank| {
            HostPicture { id: bank.moving, scale: 1., borrowed: true, ..Default::default() }
        }),
        ActiveImage::Hosted => IMAGES.with_borrow(|bank| {
            if bank.hosted == 0 {
                HostPicture { miss: 1, ..Default::default() }
            } else {
                HostPicture { id: bank.hosted, scale: 1., borrowed: true, is_hosted: true, ..Default::default() }
            }
        }),
    }
}

fn install_images(active: ActiveImage) -> ResetImages {
    media::reset();
    let late = matches!(active, ActiveImage::LateReady)
        .then(|| open_fixture_image("sample.png", true))
        .unwrap_or(0);
    let moving = matches!(active, ActiveImage::Moving)
        .then(|| open_fixture_image("sample.gif", false))
        .unwrap_or(0);
    IMAGES.with_borrow_mut(|bank| {
        bank.active = active;
        bank.late = late;
        bank.moving = moving;
        bank.hosted = 0;
    });
    loom_host_page_image_source(Some(resolve_image));
    ResetImages
}

struct HostPage {
    id: u64,
    size: [f64; 2],
    scale: f64,
    dark: bool,
    now: f64,
    wake: f64,
    moving: bool,
    needs_render: bool,
    last_surface: Option<([f64; 2], f64, bool)>,
    slots: Vec<String>,
    child: Option<(Box<HostPage>, &'static str)>,
}

impl HostPage {
    fn open(source: &str, size: [f64; 2], scale: f64, initial: &[(&str, Vec<u8>)]) -> Self {
        let options = Options {
            trust: Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let document = loom_compiler::compile(source, &options).unwrap().document;
        let bytes = document.encoded().unwrap();
        let surface = list(&[
            num(size[0]),
            num(size[1]),
            num(0.),
            num(1.),
            num(scale),
            int(HELD),
            vec![0],
            int(1),
        ]);
        let sources = document
            .functions
            .iter()
            .map(|name| list(&[text(name), int(2), int(0), int(0), int(4)]));
        let bindings = list(&sources.collect::<Vec<_>>());
        let state = list(
            &document
                .sources
                .iter()
                .map(|source| list(&[int(source.slot.into()), int(0)]))
                .collect::<Vec<_>>(),
        );
        let config = [
            b"LPI1".to_vec(),
            list(&[surface, bindings, state, theme_palette(false, &[]), vec![0], flag(true), text("drawsPins")]),
        ]
        .concat();
        let opened = loom_bridge::loom_page_open_hosted(
            bytes.as_ptr(),
            bytes.len(),
            APP,
            config.as_ptr(),
            config.len(),
            1,
            Some(measure_callback),
        ).answer;
        assert_eq!((opened.state, opened.reason), (0, 0));
        let slots = document.state.iter().map(|slot| slot.name.to_string()).collect();
        let mut page = Self {
            id: opened.id,
            size,
            scale,
            dark: false,
            now: 0.,
            wake: f64::INFINITY,
            moving: false,
            needs_render: true,
            last_surface: None,
            slots,
            child: None,
        };
        page.send(&[int(2), int(0)]);
        page.request(&[text("projectChanges"), list(&[])]);
        page.request(&[text("resume")]);
        for (name, value) in initial {
            page.set(name, value.clone());
        }
        page.needs_render = true;
        page
    }

    fn background(&self) -> u32 {
        if self.dark { NIGHT_BG } else { DAY_BG }
    }

    fn surface(&self) -> Vec<u8> {
        let flags = HELD | i64::from(self.dark);
        let field = list(&[num(8.), flag(false), flag(true)]);
        list(&[
            num(self.size[0]),
            num(self.size[1]),
            num(self.now),
            num(1.),
            num(self.scale),
            int(flags),
            vec![0],
            int(1),
            vec![0],
            vec![0],
            list(&[]),
            field,
            vec![0],
        ])
    }

    fn take_advance(&mut self, reply: &[u8]) -> Vec<usize> {
        let mut r = Reader(reply);
        if r.count().is_none() {
            return Vec::new();
        }
        if let Some(wake) = r.number() {
            self.wake = wake;
        }
        let count = r.count().unwrap_or(0);
        (0..count).filter_map(|_| r.count()).collect()
    }

    fn request(&mut self, command: &[Vec<u8>]) -> Vec<usize> {
        let packet = [b"LPS1LPI1".to_vec(), list(command)].concat();
        let reply = read_answer(loom_bridge::loom_page_advance(self.id, packet.as_ptr(), packet.len()));
        self.take_advance(&reply)
    }

    fn send(&mut self, event: &[Vec<u8>]) -> Vec<usize> {
        self.request(&[text("send"), num(self.now), list(event), flag(false)])
    }

    fn observe(&self, command: &[Vec<u8>]) -> Vec<u8> {
        let packet = [b"LPI1".to_vec(), list(command)].concat();
        read_answer(loom_bridge::loom_page_observe(self.id, packet.as_ptr(), packet.len()))
    }

    fn set(&mut self, name: &str, value: Vec<u8>) {
        let slot = self.slots.iter().position(|slot| slot == name).unwrap();
        if !self.send(&[int(0), int(slot as i64), value]).is_empty() {
            self.needs_render = true;
        }
    }

    fn set_animated(&mut self, duration: f64, name: &str, value: Vec<u8>) {
        if duration <= 0. {
            self.set(name, value);
            return;
        }
        let slot = self.slots.iter().position(|slot| slot == name).unwrap();
        if !self
            .send(&[
                int(0),
                int(slot as i64),
                value,
                int(11),
                num(duration),
                num(0.),
                text("easeOut"),
                list(&[]),
            ])
            .is_empty()
        {
            self.needs_render = true;
        }
    }

    fn set_many(&mut self, pairs: &[(&str, Vec<u8>)]) {
        let events: Vec<Vec<u8>> = pairs
            .iter()
            .map(|(name, value)| {
                let slot = self.slots.iter().position(|slot| slot == name).unwrap();
                list(&[int(0), int(slot as i64), value.clone()])
            })
            .collect();
        if !self.send(&events).is_empty() {
            self.needs_render = true;
        }
    }

    fn repaint(&mut self, dark: bool) {
        self.dark = dark;
        self.request(&[text("theme"), theme_palette(dark, &[]), vec![0]]);
        self.needs_render = true;
    }

    fn adopt_colors(&mut self, extra: &[(&str, [f64; 4])]) {
        self.request(&[text("theme"), theme_palette(self.dark, extra), vec![0]]);
        self.needs_render = true;
    }

    fn set_list_children(&mut self, reuses_children: bool, reuses_rows: bool) {
        let _ = self.observe(&[text("listChildren"), flag(reuses_children), flag(reuses_rows)]);
    }

    fn row_replay(&self) -> (usize, usize) {
        let reply = self.observe(&[text("rowReplay")]);
        let mut r = Reader(&reply);
        (r.count().unwrap(), r.count().unwrap())
    }

    fn replayed_rows(&self) -> usize {
        self.row_replay().0
    }

    fn listed_children(&self) -> usize {
        let reply = self.observe(&[text("listedChildren")]);
        let mut r = Reader(&reply);
        r.count().unwrap()
    }

    fn point_out(&mut self, kind: i64, name: &str) -> bool {
        let signs = list(&[list(&[int(kind), text(name), num(self.now)])]);
        let packet = [b"LPI1".to_vec(), list(&[num(self.now), signs])].concat();
        let ok = loom_bridge::loom_page_advance(self.id, packet.as_ptr(), packet.len()).state == 0;
        if ok {
            self.needs_render = true;
        }
        ok
    }

    fn ways(&self, picks: impl Fn(&[Instance], usize) -> bool) -> Vec<u8> {
        let ways = loom_bridge::with_page_snapshot(self.id, |s| {
            let items = s.session.instances();
            let picked = (0..items.len()).filter(|&at| picks(items, at));
            picked.map(|at| way(items, at)).collect::<Vec<_>>()
        });
        list(&ways.unwrap())
    }

    fn conceal_rects(&mut self, hide: bool) {
        let hidden = self.ways(|items, at| hide && items[at].kind == Kind::Rect as u8);
        self.needs_render = true;
        let _ = self.observe(&[text("conceal"), hidden]);
    }

    fn fly(&mut self, hidden: Option<u32>, lifted: Option<u32>) {
        let rect_of = |row: Option<u32>| {
            self.ways(|items, at| {
                let mut above = std::iter::successors(Some(at), |&at| items[at].parent.map(|parent| parent as usize));
                items[at].kind == Kind::Rect as u8 && row.is_some() && above.any(|at| items[at].row_index == row)
            })
        };
        let (hidden, lifted) = (rect_of(hidden), rect_of(lifted));
        let changes = self.observe(&[text("conceal"), hidden, lifted]);
        self.needs_render |= changes == [1];
    }

    fn read_motion(&mut self) {
        let bytes = read_answer(loom_bridge::loom_page_motion(self.id));
        self.moving = bytes[0] & 1 != 0;
        self.wake = f64::from_le_bytes(bytes[1..9].try_into().unwrap());
    }

    fn finish_input(&mut self, reply: &[u8]) {
        assert!(reply.starts_with(b"LPU1"));
        self.last_surface = Some((self.size, self.scale, self.dark));
        self.needs_render = false;
        self.read_motion();
    }

    fn scroll(&mut self, [x, y]: [f64; 2], dx: f64, dy: f64, precise: bool) {
        let place = list(&[num(x), num(y), int(0), flag(true)]);
        let event = list(&[
            int(3),
            num(x),
            num(y),
            num(dx),
            num(dy),
            int(0),
            int(0),
            flag(precise),
            int(0),
            flag(false),
        ]);
        let packet = [b"LPI1".to_vec(), list(&[self.surface(), list(&[]), place, list(&[event])])].concat();
        let reply = read_answer(loom_bridge::loom_page_input(self.id, packet.as_ptr(), packet.len()));
        self.finish_input(&reply);
    }

    fn hover(&mut self, [x, y]: [f64; 2]) {
        let place = list(&[num(x), num(y), int(0), flag(true)]);
        let event = list(&[int(2), num(x), num(y), vec![0], flag(false)]);
        let packet = [b"LPI1".to_vec(), list(&[self.surface(), list(&[]), place, list(&[event])])].concat();
        let reply = read_answer(loom_bridge::loom_page_input(self.id, packet.as_ptr(), packet.len()));
        self.finish_input(&reply);
    }

    fn frame(&mut self, now: f64) {
        self.now = now;
        let surface_key = (self.size, self.scale, self.dark);
        let needs = self.needs_render
            || self.last_surface != Some(surface_key)
            || self.moving
            || now >= self.wake;
        if needs {
            self.request(&[text("render"), self.surface(), list(&[])]);
            self.last_surface = Some(surface_key);
            self.needs_render = false;
            self.read_motion();
        }
    }

    fn show(&mut self, now: f64) {
        self.frame(now);
        window::loom_host_page_begin_at(now, false, false, 0, true, false);
        if let Some((child, name)) = &mut self.child {
            child.frame(now);
            let slot = CString::new(format!("\u{1f}{}:{name}", self.id)).unwrap();
            assert!(window::loom_host_page_child(slot.as_c_str().into(), child.id, child.background(), false));
        }
        let [width, height] = self.size.map(|side| side as f32);
        assert!(window::loom_host_page_place(
            self.id,
            width,
            height,
            self.scale as f32,
            0.,
            0.,
            1.,
            1.,
            false,
            self.background(),
            c"".into(), 0., 0., 0, 0, 0).success);
    }
}

impl Drop for HostPage {
    fn drop(&mut self) {
        loom_bridge::loom_bridge_free(self.id);
    }
}

fn way(items: &[Instance], at: usize) -> Vec<u8> {
    let mut steps = Vec::new();
    let mut next = Some(at as u32);
    while let Some(at) = next {
        let item = &items[at as usize];
        let is_row = item.parent.is_some_and(|parent| items[parent as usize].kind == Kind::ForEach as u8);
        let (nth, key) = if is_row {
            (-1, int(item.row_index.unwrap().into()))
        } else {
            let twins = items[..at as usize].iter().filter(|other| (other.parent, other.node) == (item.parent, item.node));
            (twins.count() as i64, vec![0])
        };
        steps.push([int(item.node.0.into()), int(nth), key]);
        next = item.parent;
    }
    list(&steps.into_iter().rev().flatten().collect::<Vec<_>>())
}

fn kept_pictures(handle: u64) -> Vec<LoomKeptPicture> {
    let count = window::loom_host_page_kept_picture(handle, 0).count;
    (0..count)
        .map(|index| window::loom_host_page_kept_picture(handle, index))
        .collect()
}

struct CaptureRun {
    page: HostPage,
    steps: usize,
    rate: f64,
    time: f64,
    fixed_time: Option<f64>,
    on_step: Box<dyn FnMut(&mut HostPage, usize)>,
    on_finish: Box<dyn FnMut(&mut HostPage)>,
}

thread_local! {
    static ACTIVE: RefCell<Option<CaptureRun>> = const { RefCell::new(None) };
}

fn run_capture(
    page: HostPage,
    canvas: [f64; 2],
    steps: usize,
    rate: f64,
    fixed_time: Option<f64>,
    on_step: impl FnMut(&mut HostPage, usize) + 'static,
    on_finish: impl FnMut(&mut HostPage) + 'static,
) -> (Vec<u8>, HostPage) {
    extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {
        ACTIVE.with_borrow_mut(|run| {
            let run = run.as_mut().unwrap();
            let t = run.fixed_time.unwrap_or(run.time);
            run.page.show(t);
        });
    }
    extern "C" fn step(index: u32) -> f64 {
        ACTIVE.with_borrow_mut(|run| {
            let run = run.as_mut().unwrap();
            let idx = index as usize;
            if idx >= run.steps {
                (run.on_finish)(&mut run.page);
                return -1.;
            }
            run.time = (idx + 1) as f64 / run.rate;
            run.page.now = run.fixed_time.unwrap_or(run.time);
            if let Some((child, _)) = &mut run.page.child {
                child.now = run.page.now;
            }
            (run.on_step)(&mut run.page, idx);
            0.
        })
    }
    extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
    extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {}

    let [w, h] = canvas.map(|v| v as f32);
    let scale = page.scale as f32;
    ACTIVE.set(Some(CaptureRun {
        page,
        steps,
        rate,
        time: 0.,
        fixed_time,
        on_step: Box::new(on_step),
        on_finish: Box::new(on_finish),
    }));
    let seq = CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("loom-rr-{}-{seq}.png", std::process::id()));
    let path = CString::new(file.to_str().unwrap()).unwrap();
    window::install_hooks(frame, mouse, scroll, key);
    assert!(window::loom_host_capture(path.as_c_str().into(), w, h, scale, frame, step));
    let bytes = std::fs::read(&file).unwrap();
    let _ = std::fs::remove_file(&file);
    let finished = ACTIVE.take().unwrap();
    let pixels = image::load_from_memory(&bytes).unwrap().to_rgba8().into_raw();
    (pixels, finished.page)
}

fn numbers(range: impl IntoIterator<Item = i64>) -> Vec<u8> {
    list(&range.into_iter().map(int).collect::<Vec<_>>())
}

fn rows_value(count: usize, edited: Option<usize>) -> Vec<u8> {
    let items: Vec<Vec<u8>> = (0..count)
        .map(|i| {
            let body = if Some(i) == edited {
                "edited".to_string()
            } else {
                format!("word {i} ").repeat(1 + i % 5)
            };
            let live = if i % 4 == 1 {
                if i == 25 && edited.is_some() { 2 } else { 1 }
            } else {
                0
            };
            record(&[
                ("id", int(i as i64)),
                ("title", text(&format!("Row {i}"))),
                ("body", text(&body)),
                ("live", int(live)),
            ])
        })
        .collect();
    list(&items)
}

const FEED_SOURCE: &str = r#"
state rows = []
state ink = "text"
ScrollView {
    VStack(spacing: 6) {
        for row in rows key row.id {
            HStack(spacing: 8) {
                Circle().fill("accent").frame(width: 28, height: 28)
                VStack(alignment: "leading", spacing: 3) {
                    Text(row.title).font(size: 13, weight: "bold")
                    Text(row.body).font(size: 12).color("secondary")
                    Text("plain")
                    if row.id % 4 == 0 { Text("slanted").font(size: 11).transform(matrix: [1, 0.2, 0, 1, 4, 0]) }
                    if row.id % 4 == 2 { HStack(spacing: 4) { for n in [1, 2] key n { HStack { Rect().fill("accent").frame(width: 6 + n, height: 8) } } }.replicate(count: 3, x: 30, opacity: -0.2) }
                    if row.id % 4 == 3 { Text("round the edge").font(size: 10).frame(width: 90, height: 40).alongPath(radius: 12, speed: 20) }
                    if row.live > 0 { Text("live").font(size: 11).keyframes(opacity: [1, 0.2, 1], duration: 0.4, repeat: true, restart: row.live) }
                    ZStack { Rect().fill("red").frame(width: 60, height: 20) Text("cut off here") }.frame(width: 40, height: 14).cornerRadius(5).clip()
                }
                .padding(8).background("surface").cornerRadius(10).border("separator", width: 1)
            }
            .padding(4).hoverColor("highlight").animation(0.2)
        }
    }
}
.color(ink).fillWidth().fillHeight().id("feed")
"#;

fn feed(change: &str, steps: usize, scale: f64, reuses: bool) -> (Vec<u8>, usize) {
    let size = [260., 300.];
    let source = FEED_SOURCE.replace(".padding(4)", &format!(".padding(4){change}"));
    let mut page = HostPage::open(&source, size, scale, &[("rows", rows_value(30, None))]);
    page.set_list_children(true, reuses);
    let (picture, page) = run_capture(
        page,
        size,
        steps,
        60.,
        None,
        |page, step| {
            let dy = if step % 9 == 8 {
                11.3
            } else if step % 5 == 4 {
                -3.7
            } else {
                -6.
            };
            page.scroll([100., 100.], 0., dy, true);
            match step {
                8 => page.set("rows", rows_value(30, Some(2))),
                14 => page.hover([120., 90.]),
                20 => page.set("ink", text("accent")),
                26 => page.repaint(true),
                32 => page.set_animated(0.2, "rows", rows_value(31, Some(3))),
                _ => {}
            }
        },
        |_| {},
    );
    (picture, page.replayed_rows())
}

#[test]
fn replayed_rows_look_like_painted_ones() {
    let _guard = exclusive();
    for scale in [1.0, 2.0] {
        for steps in [3, 7, 9, 13, 15, 18, 21, 25, 27, 31, 33, 37, 48] {
            let painted = feed("", steps, scale, false);
            let replayed = feed("", steps, scale, true);
            assert_eq!(painted.1, 0);
            assert!(replayed.1 > 0);
            assert_eq!(replayed.0, painted.0, "step {steps} at {scale}x");
        }
    }
}

const SHELF_SOURCE: &str = r#"
state count = 0
state late = false
VStack(spacing: 4) {
    Rect().fill("accent").frame(width: 10 + count, height: 12)
    ScrollView {
        VStack(spacing: 6) {
            for i in range(20) key i {
                HStack(spacing: 6) {
                    PICTURE
                    Rect().fill("red").frame(width: 60, height: 20)
                }
                .padding(4).background("surface").cornerRadius(8)
            }
        }
    }
    .fillWidth().grow()
}
.fillWidth().fillHeight()
"#;

fn shelf(
    picture: &str,
    active: ActiveImage,
    steps: usize,
    scrolls: bool,
    reuses: bool,
    mut each: impl FnMut(&mut HostPage, usize) + 'static,
) -> (Vec<u8>, usize) {
    let _images = install_images(active);
    let size = [160., 240.];
    let source = SHELF_SOURCE.replace("PICTURE", picture);
    let mut page = HostPage::open(&source, size, 2., &[]);
    page.set_list_children(true, reuses);
    let earlier = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let earlier_in = earlier.clone();
    let (pixels, page) = run_capture(
        page,
        size,
        steps,
        60.,
        None,
        move |page, step| {
            if step == 0 {
                earlier_in.set(page.replayed_rows());
            }
            page.set("count", int(step as i64));
            if scrolls {
                page.scroll([80., 120.], 0., if step == 5 { 4. } else { -7. }, true);
            }
            each(page, step);
        },
        |_| {},
    );
    let total = page.replayed_rows();
    (pixels, total - earlier.get())
}

#[test]
fn a_row_with_a_spinner_is_painted_again() {
    let _guard = exclusive();
    let spinner = "Spinner().frame(width: 24, height: 24)";
    for scrolls in [false, true] {
        let painted = shelf(spinner, ActiveImage::Absent, 6, scrolls, false, |_, _| {});
        let copied = shelf(spinner, ActiveImage::Absent, 6, scrolls, true, |_, _| {});
        assert_eq!(copied.1, 0, "scrolls: {scrolls}");
        assert_eq!(copied.0, painted.0, "scrolls: {scrolls}");
    }
}

#[test]
fn rows_with_one_picture_in_two_colors_are_copied() {
    let _guard = exclusive();
    let one = "\"accent\"";
    let two = "i % 2 == 0 ? \"accent\" : \"red\"";
    let swapped = "(i % 2 == 0) == (count < 3) ? \"accent\" : \"red\"";
    let blinks = "i == 1 && count % 2 == 0 ? \"green\" : i % 2 == 0 ? \"accent\" : \"red\"";
    for (name, active) in [
        ("star.fill", ActiveImage::Absent),
        ("late", ActiveImage::LateReady),
        ("hosted", ActiveImage::Hosted),
    ] {
        let shown = |color: &str, steps: usize, scrolls: bool, reuses: bool| {
            let picture = format!("Image(\"{name}\").color({color}).tint({color}).frame(width: 24, height: 24)");
            let name_s = name.to_string();
            let color_s = color.to_string();
            shelf(&picture, active, steps, scrolls, reuses, move |page, step| {
                if step == 0 && name_s == "hosted" {
                    let id = media::loom_image_create();
                    let white = [255u8, 255, 255, 255];
                    assert!(media::loom_image_push(id, 1, 1, Some((&white[..]).into())));
                    IMAGES.with_borrow_mut(|bank| {
                        bank.hosted = id;
                    });
                }
                if step == 7 && reuses {
                    for pic in kept_pictures(page.id) {
                        if pic.id != 0 {
                            assert_ne!(pic.tint, 0, "{name_s}");
                            assert_eq!(media::loom_image_keep(pic.id, pic.tint), pic.stamp, "{name_s} {color_s}");
                        }
                    }
                }
            })
        };
        for scrolls in [false, true] {
            assert_ne!(shown(two, 8, scrolls, true).0, shown(one, 8, scrolls, true).0);
            for color in [two, swapped, blinks] {
                for steps in [5, 8] {
                    assert_eq!(
                        shown(color, steps, scrolls, true).0,
                        shown(color, steps, scrolls, false).0,
                        "{name} {color}, scrolls: {scrolls}, step {steps}"
                    );
                }
            }
            if name == "late" {
                continue;
            }
            let still = shown(one, 8, scrolls, true).1;
            assert!(still > 0);
            assert_eq!(shown(two, 8, scrolls, true).1, still, "{name}");
            let swap_replayed = shown(swapped, 8, scrolls, true).1;
            assert!(swap_replayed >= 1 && swap_replayed < still, "{name}: {swap_replayed} not in 1..{still}");
        }
    }
}

#[test]
fn an_icon_gives_way_to_a_picture_that_arrives_late() {
    let _guard = exclusive();
    let shown = |reuses: bool, arrives: bool| {
        shelf(
            "Image(late ? \"late\" : \"leaf\").frame(width: 24, height: 24).crossfade(0.1)",
            ActiveImage::Leaf,
            20,
            false,
            reuses,
            move |page, step| match step {
                0 => {
                    let id = open_fixture_image("sample.png", true);
                    IMAGES.with_borrow_mut(|bank| bank.late = id);
                }
                3 => {
                    IMAGES.with_borrow_mut(|bank| bank.active = ActiveImage::LateLoading);
                    page.set("late", flag(true));
                }
                8 if arrives => IMAGES.with_borrow_mut(|bank| {
                    bank.active = ActiveImage::LateReady;
                }),
                _ => {}
            },
        )
        .0
    };
    let painted = shown(false, true);
    assert_ne!(painted, shown(false, false));
    assert_eq!(shown(true, true), painted);
}

const DEEP: &str = ".rotation3D(30, axis: \"y\", perspective: 300)";

fn scrolled(row: &str, height: usize, dy: f64, scale: f64, look: &str, reuses: bool) -> (Vec<u8>, usize) {
    let size = [120., 200.];
    let items = (0..20).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
    let source = format!(
        "ScrollView {{ for n in [{items}] key n {{ VStack(alignment: \"leading\") {{ {row} }}.frame(width: 80, height: {height}) }} }}.fillWidth().fillHeight(){look}"
    );
    let mut page = HostPage::open(&source, size, scale, &[]);
    page.set_list_children(true, reuses);
    let (pixels, page) = run_capture(
        page,
        size,
        16,
        60.,
        Some(1.),
        move |page, _| {
            page.scroll([60., 60.], 0., dy, true);
        },
        |_| {},
    );
    (pixels, page.replayed_rows())
}

#[test]
fn the_rows_of_a_list_turned_with_depth_stay_in_place() {
    let _guard = exclusive();
    let row = "Rect().fill(\"red\").frame(width: 30, height: 12)";
    let painted = scrolled(row, 30, -2., 1., DEEP, false);
    let shown = scrolled(row, 30, -2., 1., DEEP, true);
    assert_eq!(shown.0, painted.0);
    assert_ne!(shown.0, scrolled(row, 30, -2., 1., "", true).0);
}

#[test]
fn a_row_is_painted_in_every_frame_while_a_path_moves_a_view_in_it() {
    let _guard = exclusive();
    let row = "Rect().fill(\"red\").frame(width: 30, height: 12)";
    let path = ".scrollPath(offset: 0, at: [0, 100], x: [0, 40])";
    let moved = format!("{row}{path}");
    let painted = scrolled(&moved, 30, -2., 1., "", false);
    let shown = scrolled(&moved, 30, -2., 1., "", true);
    assert_eq!(shown.0, painted.0);
    assert_ne!(shown.0, scrolled(row, 30, -2., 1., "", true).0);
    assert!(scrolled(row, 30, -2., 1., "", true).1 > 0);
}

#[test]
fn a_row_with_a_matrix_is_painted_in_every_frame() {
    let _guard = exclusive();
    for matrix in ["[1.1, 0, 0, 1.1, 8, 0]", "[1, 0.1, 0, 0.9, 0, 0]"] {
        let change = format!(".transform(matrix: {matrix})");
        for steps in [9, 33] {
            let painted = feed(&change, steps, 1., false);
            let shown = feed(&change, steps, 1., true);
            assert_eq!(shown.1, 0);
            assert_eq!(shown.0, painted.0, "{matrix} step {steps}");
        }
    }
}

const LIST_SOURCE: &str = r#"
state rows = []
state open = -1
state marked = -1
state gone = -1
ScrollView {
    VStack(spacing: 4) {
        for row in rows key row {
            if row != gone {
                HStack(spacing: 6) {
                    Rect().fill("accent").frame(width: open == row ? 90 : 20, height: 20).opacity(open == row ? 0.4 : 1)
                    if row == 3 { Circle().fill("red").frame(width: 8, height: 8).keyframes(opacity: [0.2, 1], duration: 0.05) }
                    Text("Row \(row)").font(size: 13)
                    if marked == row { HStack { Rect().fill(open == row ? "accent" : "red").frame(width: 16, height: 16) }.transition("fade/0.2/linear|fade/0.2/linear") }
                }
                .padding(4).fillWidth().background(open == row ? "highlight" : "surface").transition("fade/0.2/linear|fade/0.2/linear")
            }
        }
    }
}
.fillWidth().fillHeight()
"#;

fn play(
    source: &str,
    steps: usize,
    scale: f64,
    reuses: bool,
    mut act: impl FnMut(usize, &mut HostPage) + 'static,
) -> (Vec<u8>, Vec<usize>) {
    let _images = install_images(ActiveImage::Absent);
    let size = [260., 300.];
    let mut page = HostPage::open(source, size, scale, &[("rows", numbers(0..40))]);
    page.set_list_children(true, reuses);
    let counts = std::rc::Rc::new(RefCell::new(Vec::new()));
    let counts_in = counts.clone();
    let (pixels, page) = run_capture(
        page,
        size,
        steps,
        60.,
        None,
        move |page, step| {
            counts_in.borrow_mut().push(page.replayed_rows());
            act(step, page);
        },
        |_| {},
    );
    counts.borrow_mut().push(page.replayed_rows());
    let counts = counts.borrow();
    let replays = counts.windows(2).map(|w| w[1] - w[0]).collect();
    (pixels, replays)
}

fn compare(source: &str, steps: &[usize], scale: f64, act: impl Fn(usize, &mut HostPage) + Copy + 'static) {
    for &count in steps {
        let painted = play(source, count, scale, false, act);
        let replayed = play(source, count, scale, true, act);
        assert_eq!(replayed.0, painted.0, "step {count} at {scale}x");
    }
}

#[test]
fn rows_of_the_last_frame_are_not_replayed_where_a_view_flies() {
    let source = r#"
state rows = []
ScrollView {
    VStack(alignment: .leading, spacing: 10) {
        for row in rows key row {
            ZStack(alignment: .topLeading) {
                Rect().fill("accent").frame(width: 100 + row, height: 30)
            }.frame(width: 90, height: 24, alignment: .topLeading).clip()
        }
    }
}.fillWidth().fillHeight()
"#;
    let act = |step: usize, page: &mut HostPage| match step {
        4 => page.fly(Some(2), None),
        10 => page.fly(None, None),
        14 => page.set("rows", numbers([90].into_iter().chain(0..40))),
        15 => page.fly(None, Some(0)),
        22 => page.fly(None, None),
        _ => page.scroll([100., 100.], 0., if step % 2 == 0 { -1. } else { 1. }, true),
    };
    let mut pictures = Vec::new();
    for steps in [4, 6, 8, 14, 16, 20, 26] {
        let (painted, none) = play(source, steps, 1., false, act);
        let (replayed, rows) = play(source, steps, 1., true, act);
        assert!(none.iter().all(|&rows| rows == 0));
        assert!(rows.iter().any(|&rows| rows > 0), "{rows:?}");
        assert_eq!(replayed, painted, "step {steps}");
        pictures.push(replayed);
    }
    assert_ne!(pictures[0], pictures[1]);
    assert_eq!(pictures[0], pictures[3]);
    assert_ne!(pictures[5], pictures[6]);
}

#[test]
fn a_shader_fill_in_the_air_is_computed_once() {
    let source = r##"
shader halves """
LOOM_FILL(halves) { return position.x < u.size.x * 0.5 ? half4(1, 0, 0, 1) : half4(0, 0, 1, 1); }
"""
state rows = []
state beat = 0
ZStack(alignment: .topLeading) {
    for row in rows key row {
        ZStack { MetalView("halves").frame(width: 50, height: 40) }.frame(width: 50, height: 20).clip()
    }
    Rect().fill("#00ff00").frame(width: 10 + beat, height: 10).margin(top: 100)
}.fillWidth().fillHeight()
"##;
    let _images = install_images(ActiveImage::Absent);
    for steps in 1..=3 {
        let fly = |lifts: bool| {
            let page = HostPage::open(source, [100., 120.], 1., &[("rows", numbers(0..1))]);
            run_capture(page, [100., 120.], steps, 60., None, move |page, step| {
                if step == 0 && lifts { page.fly(None, Some(0)); }
                page.set("beat", int(step as i64));
            }, |_| {})
        };
        let ((resting, _), (flying, page)) = (fly(false), fly(true));
        let at = |picture: &[u8], x: usize, y: usize| picture[(y * 100 + x) * 4..][..4].to_vec();
        for (x, color) in [(10, [255, 0, 0, 255]), (40, [0, 0, 255, 255])] {
            assert_eq!([at(&resting, x, 10), at(&flying, x, 10), at(&flying, x, 30)], [color; 3]);
            assert_ne!(at(&resting, x, 30), color);
        }
        let draws = loom_bridge::with_page_snapshot(page.id, |s| {
            s.display.drawing().unwrap().fill_draws.load(Ordering::Relaxed)
        });
        assert_eq!(draws, Some(1), "{steps} frames");
    }
}

#[test]
fn a_page_stays_while_a_view_flies_out_of_a_row() {
    let _guard = exclusive();
    let _images = install_images(ActiveImage::Absent);
    let still = r##"Circle().fill("#00aa00").frame(width: 60, height: 30)"##;
    let flying = |look: &str| format!(r##"Rect().fill(on ? "#ff0000" : "#0000ff").frame(width: 20, height: 20){look}.margin(leading: 70, top: 5)"##);
    let row = |view: &str| format!("ZStack(alignment: .topLeading) {{ {still} {view} }}");
    let column = |row: &str| format!("VStack(spacing: 4) {{ for row in rows key row {{ {row} }} }}");
    let fades = r#".transition("fade/0.1/linear|fade/0.1/linear")"#;
    let fading = |view: &str| column(&format!("{}{fades}", row(view)));
    let simple = row(&flying(""));
    for (name, content) in [
        ("a row", column(&simple)),
        ("a list inside an if", format!("if shown {{ {} }}", column(&simple))),
        ("a row with a transition", fading(&flying(""))),
        ("a transition inside a transition", column(&format!("ZStack {{ {simple}{fades} }}{fades}"))),
        ("a view with a transition", fading(&flying(fades))),
        ("two views that fly", fading(&format!("{} {}", flying(""), flying(".offset(x: -40)")))),
        ("a view that fades", fading(&flying(".opacity(on ? 0.4 : 1)"))),
        ("a view that shrinks", fading(&flying(".scale(on ? 0.5 : 1)"))),
        ("a matched view", fading(&flying(r#".matchedGeometry("disc" + row)"#))),
    ] {
        let source = format!("state rows = []\nstate on = false\nstate shown = true\nZStack(alignment: .topLeading) {{ {content} }}.fillWidth().fillHeight()");
        let picture = |steps: usize, hidden: Option<u32>, lifted: Option<u32>| {
            let page = HostPage::open(&source, [100., 120.], 1., &[("rows", numbers(0..1))]);
            run_capture(page, [100., 120.], steps, 20., None, move |page, step| match step {
                1 => page.set("rows", numbers(0..2)),
                2 => {
                    page.fly(hidden, lifted);
                    page.set_animated(0.4, "on", flag(true));
                }
                6 => page.set("rows", numbers(0..1)),
                _ => {}
            }, |_| {}).0
        };
        let resting = picture(6, None, None);
        assert_ne!(picture(6, Some(1), None), resting, "{name}, the view is found");
        assert_eq!(picture(6, None, Some(0)), resting, "{name}, the first row");
        assert_eq!(picture(6, None, Some(1)), resting, "{name}, the last row");
        assert_eq!(picture(8, None, Some(0)), picture(8, None, None), "{name}, a neighbour leaves");
        assert_eq!(picture(8, None, Some(1)), picture(8, Some(1), None), "{name} leaves");
    }
}

#[test]
fn a_view_keeps_its_particles_above_other_views_and_in_the_air() {
    for look in ["", ".aboveNatives()"] {
        let source = format!(r##"
state rows = []
ZStack(alignment: .topLeading) {{
    for row in rows key row {{ Rect().fill("#0000ff").frame(width: 50, height: 40){look}.particles(style: "spoiler") }}
}}.fillWidth().fillHeight()
"##);
        let mut page = HostPage::open(&source, [100., 120.], 1., &[("rows", numbers(0..1))]);
        let emitting = |page: &HostPage| {
            loom_bridge::with_page_snapshot(page.id, |s| {
                let scene = s.display.drawing()?;
                s.session.instances().iter().enumerate().find_map(|(at, item)| {
                    let element = s.layout.element(at)?;
                    (s.layout.draws_particles(element) && scene.has_particles(s.layout, element)).then_some(item.identity)
                })
            }).unwrap()
        };
        page.frame(0.1);
        let dust = emitting(&page);
        assert!(dust.is_some(), "{look}");
        for (time, lifted) in [(0.2, None), (0.3, Some(0)), (0.4, Some(0)), (0.7, Some(0)), (0.8, None)] {
            page.fly(None, lifted);
            page.frame(time);
            assert_eq!(emitting(&page), dust, "{look} {time}");
        }
        page.set("rows", numbers(0..0));
        page.frame(0.9);
        assert_eq!(emitting(&page), None, "{look}");
    }
}

#[test]
fn rows_replay_while_another_row_moves() {
    let _guard = exclusive();
    let act = |step: usize, page: &mut HostPage| {
        if step == 3 {
            page.set_animated(0.3, "open", int(3));
        }
        if step == 10 {
            page.set_animated(0.3, "open", int(5));
        }
    };
    compare(LIST_SOURCE, &[4, 5, 8, 11, 12, 17, 21, 22, 23, 28, 29, 30, 34], 2., act);
    let replays = play(LIST_SOURCE, 40, 2., true, act).1;
    assert!(*replays[6..30].iter().min().unwrap() >= 6);
    assert!(*replays.last().unwrap() > *replays[6..30].iter().max().unwrap());
}

#[test]
fn rows_are_drawn_afresh_only_while_one_of_them_pulses() {
    let _guard = exclusive();
    let source = r#"
state rows = []
ScrollView {
    VStack(spacing: 4) { for row in rows key row { HStack { Rect().fill("accent").frame(width: 60, height: 20).id("row-" + row) }.padding(4).fillWidth() } }
}
.fillWidth().fillHeight()
"#;
    let act = |step: usize, page: &mut HostPage| {
        if step == 10 {
            assert!(page.point_out(0, "row-3"));
        }
    };
    compare(source, &[12, 40, 68, 75], 2., act);
    let replays = play(source, 90, 2., true, act).1;
    assert!(*replays[5..10].iter().min().unwrap() > 0);
    assert_eq!(*replays[12..68].iter().max().unwrap(), 0);
    assert!(*replays[80..].iter().min().unwrap() > 0);
}

#[test]
fn a_row_lights_up_in_its_card_while_the_other_rows_replay() {
    let _guard = exclusive();
    let source = r#"
state rows = []
ScrollView {
    VStack(spacing: 4) {
        for row in rows key row {
            VStack(spacing: 0) { Rect().fill("red").frame(width: 60, height: 14) Rect().fill("accent").frame(width: 40, height: 14).id("lit-" + row) }.padding(4).fillWidth().background("surface").cornerRadius(9).clip().id("card-" + row)
        }
    }
}
.fillWidth().fillHeight()
"#;
    let act = |step: usize, page: &mut HostPage| {
        if step == 0 {
            page.adopt_colors(&[("focus", [1., 0., 0., 1.])]);
        }
        if step == 10 {
            assert!(page.point_out(2, "lit-3"));
        }
    };
    compare(source, &[12, 40, 68, 75], 2., act);
    assert_ne!(play(source, 40, 2., true, act).0, play(source, 5, 2., true, act).0);
    assert_eq!(play(source, 75, 2., true, act).0, play(source, 5, 2., true, act).0);
    assert!(*play(source, 90, 2., true, act).1[5..].iter().min().unwrap() > 0);
}

#[test]
fn rows_that_leave_the_window_during_an_animated_change() {
    let _guard = exclusive();
    compare(LIST_SOURCE, &[4, 5, 7, 9, 10, 12, 15, 16, 19, 24, 27, 33, 36], 2., |step, page| {
        if step == 3 {
            let mut order: Vec<i64> = (1..40).collect();
            order.push(0);
            page.set_animated(0.3, "rows", numbers(order));
        }
        if step == 8 {
            let mut order = vec![1, 2, 100, 3];
            order.extend(5..40);
            order.push(0);
            page.set_animated(0.3, "rows", numbers(order));
        }
        if step == 14 {
            let mut order = vec![35, 1, 2, 100, 3];
            order.extend(5..35);
            order.extend(36..40);
            order.push(0);
            page.set_animated(0.3, "rows", numbers(order));
        }
    });
}

#[test]
fn a_row_that_leaves_while_its_view_flies_stays_inside_its_scroll_view() {
    let _guard = exclusive();
    let source = r##"
state rows = []
state on = false
VStack(spacing: 0) {
    Circle().fill("#888888").frame(width: 100, height: 580)
    ScrollView { VStack(spacing: 4) {
        for row in rows key row {
            ZStack(alignment: .topLeading) {
                Circle().fill("#00aa00").frame(width: 60, height: 30)
                Rect().fill(on ? "#ff0000" : "#0000ff").frame(width: 20, height: 20).margin(leading: 70, top: 5)
            }.transition("fade/0.1/linear|fade/1/linear")
        }
        Circle().fill("#cccc00").frame(width: 60, height: 600)
    } }.scrollIndicators(false).fillWidth().frame(height: 120)
}.fillWidth().fillHeight()
"##;
    let size = [100., 700.];
    let draw = |steps: usize, flies: bool, by: f64| {
        let _images = install_images(ActiveImage::Absent);
        let page = HostPage::open(source, size, 1., &[("rows", numbers(0..2))]);
        let act = move |page: &mut HostPage, step: usize| match step {
            2 if flies => page.fly(None, Some(1)),
            6 => page.set("rows", numbers(0..1)),
            8 => page.scroll([50., 640.], 0., -by, true),
            _ => {}
        };
        let (pixels, page) = run_capture(page, size, steps, 20., None, act, |_| {});
        let (header, list) = pixels.split_at(100 * 580 * 4);
        (header.to_vec(), list.to_vec(), page.wake)
    };
    let (header, ..) = draw(1, false, 0.);
    for by in [0., 300., 400., 500.] {
        for steps in [10, 12, 18, 26] {
            let (above, list, wake) = draw(steps, true, by);
            assert!(above == header, "over the header after {steps} steps, scrolled by {by}, next frame at {wake}");
            if by == 0. && steps < 18 {
                let circle = |list: &[u8]| list[(49 * 100 + 12) * 4..][..3].to_vec();
                assert_eq!(circle(&list), circle(&draw(steps, false, by).1), "the row fades in its place");
                assert_ne!(circle(&list), circle(&draw(26, true, by).1), "the row fades in its place");
            }
        }
    }
}

const LEAVING_LIST: &str = r#"
if open < 0 {
    VStack(spacing: 4) {
        for row in rows key row {
            HStack(spacing: 6) {
                Rect().fill("red").frame(width: 20, height: 20).matchedGeometry("card\(row)").animation("linear", duration: 0.2)
                Text("Row \(row)").font(size: 13)
            }
            .padding(4).fillWidth().background("surface")
        }
    }.transition("fade/0.2/linear|fade/0.2/linear")
}
"#;

const ARRIVING_CARD: &str = r#"
if open >= 0 { Rect().fill("accent").frame(width: 120, height: 90).matchedGeometry("card\(open)").animation("linear", duration: 0.2).margin(leading: 100, top: 150) }
"#;

#[test]
fn a_leaving_row_does_not_keep_the_view_that_moved_out() {
    let _guard = exclusive();
    for order in [
        format!("{LEAVING_LIST}\n{ARRIVING_CARD}"),
        format!("{ARRIVING_CARD}\n{LEAVING_LIST}"),
    ] {
        let source = format!("state rows = []\nstate open = -1\nZStack(alignment: .topLeading) {{ {order} }}.fillWidth().fillHeight()");
        compare(&source, &[2, 4, 5, 6, 9, 14, 18, 24, 30, 40], 2., |step, page| {
            if step == 3 {
                page.set("open", int(3));
            }
            if step == 20 {
                page.set("open", int(-1));
            }
        });
    }
}

#[test]
fn a_view_that_moves_out_of_a_row_past_the_window() {
    let _guard = exclusive();
    let source = r#"
state rows = []
state open = false
ZStack(alignment: .topLeading) {
    ScrollView {
        VStack(spacing: 4) {
            for row in rows key row {
                HStack(spacing: 6) {
                    Rect().fill("accent").frame(width: 20, height: 20)
                    if row == 20 && !open { Rect().fill("red").frame(width: 30, height: 20).matchedGeometry("card") }
                }.padding(4).fillWidth().background("surface")
            }
        }
    }.fillWidth().fillHeight()
    if open { Rect().fill("red").frame(width: 60, height: 40).margin(leading: 100, top: 60).matchedGeometry("card").animation("linear", duration: 0.3) }
}.fillWidth().fillHeight()
"#;
    for duration in [0., 0.3] {
        let act = move |step: usize, page: &mut HostPage| {
            if step == 3 {
                page.set_animated(duration, "open", flag(true));
            }
        };
        compare(source, &[3, 4, 5, 8, 12, 16, 24], 2., act);
        assert!(play(source, 12, 2., true, act).0 != play(source, 24, 2., true, act).0);
    }
}

#[test]
fn rows_replay_while_another_fades() {
    let _guard = exclusive();
    let act = |step: usize, page: &mut HostPage| match step {
        3 => page.set("marked", int(2)),
        8 => page.set("marked", int(4)),
        9 => page.set_animated(0.3, "open", int(4)),
        14 => page.set("gone", int(1)),
        22 => page.set("gone", int(5)),
        _ => {}
    };
    compare(LIST_SOURCE, &[4, 5, 9, 10, 12, 15, 16, 20, 23, 25, 27, 30, 36], 2., act);
    let replays = play(LIST_SOURCE, 40, 2., true, act).1;
    assert!(*replays[5..14].iter().min().unwrap() >= 5);
}

#[test]
fn rows_that_enter_with_keyframes_keep_their_clock() {
    let _guard = exclusive();
    let source = r#"
state rows = []
state open = false
VStack(spacing: 2) {
    for row in rows key row {
        if open { ZStack { Rect().fill("red").frame(width: 12, height: 12) }.keyframes(opacity: [1, 0.2, 1], duration: 0.3, repeat: true).transition("grow/0.2/linear|") }
    }
}
"#;
    compare(source, &[3, 4, 5, 6, 9, 14, 20], 2., |step, page| {
        if step == 2 {
            page.set("open", flag(true));
        }
    });
}

#[test]
fn rows_that_move_to_an_edge_between_pixels() {
    let _guard = exclusive();
    let source = r#"
state rows = []
ZStack(alignment: .topLeading) {
    ScrollView {
        VStack(spacing: 3) {
            for row in rows key row { ZStack(alignment: .topLeading) { Rect().fill("red").frame(width: 60, height: 12).offset(y: 1) }.frame(width: 80, height: 16) }
        }
    }.fillWidth().frame(height: 110)
}.padding(0.13).fillWidth().fillHeight()
"#;
    let act = |step: usize, page: &mut HostPage| {
        if step == 3 || step == 8 {
            page.scroll([100., 60.], 0., if step == 3 { -24. } else { 19. }, true);
        }
    };
    compare(source, &[4, 7, 9, 10, 12], 1., act);
    compare(source, &[4, 7, 9, 10, 12], 2., act);
}

#[test]
fn views_inside_a_clipped_row_replay_while_it_moves() {
    let _guard = exclusive();
    let source = r#"
state rows = []
ScrollView {
    VStack(spacing: 4) {
        for row in rows key row {
            HStack(spacing: 6) {
                Rect().fill("red").frame(width: 10, height: 10).keyframes(opacity: [0.2, 1], duration: 5)
                ZStack { Rect().fill("accent").frame(width: 60, height: 30) }.frame(width: 40, height: 20)
            }.padding(4).background("surface").clip()
        }
    }
}.fillWidth().fillHeight()
"#;
    let act = |_: usize, page: &mut HostPage| {
        page.scroll([100., 100.], 0., -6., true);
    };
    compare(source, &[3, 6, 9], 2., act);
    let replays = play(source, 9, 2., true, act).1;
    assert!(*replays[4..].iter().min().unwrap() > 5);
}

fn scroll_at_edge(step: usize, page: &mut HostPage, last_delta: f64) {
    match step {
        4 | 5 => page.scroll([100., 100.], 0., -7., true),
        9 => page.set("tall", num(231.)),
        13 => page.set("tall", num(190.)),
        17 => page.scroll([100., 100.], 0., last_delta, true),
        _ => {}
    }
}

#[test]
fn a_view_that_the_host_hides_inside_a_row() {
    let _guard = exclusive();
    let act = |step: usize, page: &mut HostPage| {
        if step == 4 || step == 10 {
            page.conceal_rects(step == 4);
        }
    };
    compare(LIST_SOURCE, &[5, 6, 9, 11, 12, 15], 2., act);
    let replays = play(LIST_SOURCE, 16, 2., true, act).1;
    assert!(replays[8] > 5);
    assert!(replays[14] > 5);
}

const RAISED: &str = r#"Rect().fill("red").frame(width: 50, height: 20).zIndex(1) Rect().fill("accent").frame(width: 30, height: 30)"#;

fn messages(part: &str, steps: usize, scale: f64, resizes: Range<usize>, reuses: bool) -> (Vec<u8>, usize, usize, usize) {
    let active = if part.contains("moving") {
        ActiveImage::Moving
    } else if part.contains("still") {
        ActiveImage::Hosted
    } else {
        ActiveImage::Absent
    };
    let _images = install_images(active);
    if part.contains("still") {
        IMAGES.with_borrow_mut(|bank| bank.hosted = open_fixture_image("sample.png", true));
    }
    let size = [200., 220.];
    let items = (0..20).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
    let source = format!(
        "ScrollView {{ for n in [{items}] key n {{ ZStack(alignment: .topLeading) {{ {part} Text(\"Row \\(n)\").font(size: 12) }}.fillWidth().frame(height: 36).hoverColor(\"highlight\") }} }}.fillWidth().fillHeight()"
    );
    let mut page = HostPage::open(&source, size, scale, &[]);
    page.set_list_children(true, reuses);
    let kept = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let kept_in = kept.clone();
    let masked = reuses && part.contains("still");
    let (pixels, page) = run_capture(
        page,
        size,
        steps,
        60.,
        None,
        move |page, step| {
            if resizes.contains(&step) {
                page.size[0] = size[0] - ((step * 7) % 60) as f64;
            } else if step % 3 != 2 {
                page.scroll([60., 60.], 0., if step % 7 == 6 { 5.5 } else { -4. }, true);
            }
            if step == 9 {
                page.hover([80., 90.]);
            }
        },
        move |page| {
            kept_in.set(window::loom_host_page_kept_picture(page.id, 0).rows as usize);
            if masked {
                let tints: HashSet<_> = kept_pictures(page.id).iter().map(|picture| picture.tint).filter(|&tint| tint != 0).collect();
                assert_eq!(tints.len(), 2, "each color of the mask is kept");
            }
        },
    );
    let (replayed, resting) = page.row_replay();
    (pixels, replayed, kept.get(), resting)
}

#[test]
fn rows_with_other_masks_look_like_painted_ones() {
    let _guard = exclusive();
    for part in [
        r#"ZStack { Rect().fill("red").frame(width: 40, height: 20) Text("cut").font(size: 14) }.frame(width: 40, height: 20).mask("capsule")"#,
        r#"HStack { Text("12").font(size: 10) }.frame(width: 40, height: 20).glass(radius: 10, tint: "accent", border: true, shadow: true, look: "baked")"#,
        r#"Rect().fill("red").frame(width: 40, height: 20).mask(image: "missing")"#,
        r#"Text("loading").font(size: 14).mask("shimmer")"#,
        r#"Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).mask(path: "M0 0H40V10H20V20H0Z")"#,
        r#"Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).mask(path: "M6 10 H34", outline: [12, 6], fillRule: "evenOdd")"#,
        r#"Rect().fill("red").frame(width: 40, height: 20).mask { Circle().fill("text").frame(width: 14, height: 14) }"#,
    ] {
        for steps in [2, 8, 13, 24] {
            let painted = messages(part, steps, 1., 0..0, false);
            let copied = messages(part, steps, 1., 0..0, true);
            assert_eq!(copied.0, painted.0, "{part} step {steps}");
        }
    }
}

#[test]
fn a_row_with_a_moving_or_missing_mask_picture_is_painted_in_every_frame() {
    let _guard = exclusive();
    for name in ["moving", "missing"] {
        let part = format!("Rect().fill(\"red\").frame(width: 40, height: 20).mask(image: \"{name}\")");
        assert_eq!(messages(&part, 13, 1., 0..0, true).2, 0, "{name}");
    }
}

#[test]
fn a_child_raised_inside_a_component_is_painted_on_top() {
    let _guard = exclusive();
    let page_shot = |body: &str| {
        let source = format!(
            "component Card() {{ ZStack {{ for part in [1] key part {{ content }} Rect().fill(\"accent\").frame(width: 30, height: 30) }} }} for n in [1, 2] key n {{ {body} }}"
        );
        let size = [80., 120.];
        let page = HostPage::open(&source, size, 1., &[]);
        run_capture(page, size, 3, 60., Some(0.), |_, _| {}, |_| {}).0
    };
    let red = r#"Rect().fill("red").frame(width: 50, height: 20)"#;
    assert_eq!(page_shot(&format!("Card {{ {red}.zIndex(1) }}")), page_shot(&format!("ZStack {{ {RAISED} }}")));
    assert_ne!(page_shot(&format!("Card {{ {red}.zIndex(1) }}")), page_shot(&format!("Card {{ {red} }}")));
}

#[test]
fn rows_rest_while_their_list_is_resized_and_are_copied_afterwards() {
    let _guard = exclusive();
    for steps in [6, 12, 21, 40] {
        let painted = messages(RAISED, steps, 1., 3..20, false);
        let copied = messages(RAISED, steps, 1., 3..20, true);
        assert_eq!(copied.0, painted.0, "step {steps}");
    }
    let resized = messages(RAISED, 20, 1., 3..20, true);
    let settled = messages(RAISED, 40, 1., 3..20, true);
    assert!(resized.3 > 3);
    assert_eq!(settled.3, 0);
    assert!(settled.1 > resized.1 + 40);
}

fn lively(order: &str) -> String {
    format!(
        r#"
state rows = []
state open = -1
state tall = 205
ZStack(alignment: .topLeading) {{
    ScrollView {{
        VStack(spacing: 4) {{
            {order}
            for row in rows key row {{
                ZStack(alignment: .topLeading) {{
                    {RAISED}
                    Rect().fill("green").border("accent", width: 3).frame(width: 40, height: 20).offset(x: 60, y: 26).mask("circle")
                    Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).offset(x: 110).mask("capsule")
                    HStack {{ Text("12").font(size: 10) }}.frame(width: 40, height: 20).glass(radius: 10, tint: "accent", border: false, shadow: false, look: "baked").offset(x: 160)
                    Rect().fill("accent").frame(width: open == row ? 90 : 20, height: 8).offset(y: 24).opacity(open == row ? 0.4 : 1)
                    Text("Row \(row)").font(size: 12)
                }}.frame(width: 220, height: 36)
            }}
        }}
    }}.fillWidth().frame(height: tall)
}}.fillWidth().fillHeight()
"#
    )
}

#[test]
fn masks_and_raised_children_at_the_edge_are_copied_in_their_place() {
    let _guard = exclusive();
    let source = lively("");
    let act = |step: usize, page: &mut HostPage| scroll_at_edge(step, page, -81.);
    for scale in [1.0, 1.5, 2.0] {
        let mut steps = vec![3, 5, 6, 7, 10, 11, 14, 15];
        if scale != 1.5 {
            steps.extend([18, 19, 22]);
        }
        compare(&source, &steps, scale, act);
    }
    let replays = play(&source, 22, 2., true, act).1;
    assert_eq!([replays[2], replays[8], replays[12], replays[21]], [40, 40, 40, 40]);
}

#[test]
fn masks_and_raised_children_are_copied_beside_an_animation() {
    let _guard = exclusive();
    let source = lively("");
    let act = |step: usize, page: &mut HostPage| {
        if step == 3 {
            page.set_animated(0.3, "open", int(1));
        }
        if step == 10 {
            page.set_animated(0.3, "open", int(3));
        }
        if step == 13 || step == 16 {
            page.scroll([100., 100.], 0., -9., true);
        }
    };
    for scale in [1.0, 2.0] {
        compare(&source, &[4, 5, 8, 11, 12, 14, 17, 18, 22, 29, 34], scale, act);
    }
    assert!(*play(&source, 40, 2., true, act).1[6..10].iter().min().unwrap() >= 39);
}

#[test]
fn rows_beside_a_raised_neighbour_are_copied() {
    let _guard = exclusive();
    let neighbour = r#"Rect().fill("red").frame(width: 200, height: 20).offset(y: 12).zIndex(1)"#;
    let source = lively(neighbour);
    let act = |step: usize, page: &mut HostPage| {
        if step == 6 {
            page.scroll([100., 100.], 0., -9., true);
        }
    };
    compare(&source, &[3, 5, 7, 8, 12], 2., act);
    assert!(play(&source, 12, 2., true, act).1[4] >= 40);
}

const NEST_SOURCE: &str = r#"
state rows = []
state wide = false
state shown = true
state ink = "text"
VStack(spacing: 4) {
    if count(rows) > 9 { Rect().fill("accent").frame(width: 60, height: 14) }
    if shown {
        for row in rows key row.id {
            if row.live > 0 {
                for part in [1, 2] key part { HStack { Text("part \(part) of \(row.title)").font(size: 11) if wide { Rect().fill("accent").frame(width: 9, height: 9) } }.zIndex(part == 1 ? row.live : 0) }
            } else if row.id % 3 != 0 {
                Text(row.title).font(size: 12).hidden(row.id == 2 && wide).hoverColor("highlight").animation(0.2)
            }
            if row.id % 5 == 4 { ViewThatFits { if wide { Text("too wide for this window, so it is left out") } Text("fits") } }
        }
    } else {
        Text("nothing")
    }
    ZStack { if wide { Rect().fill("red").zIndex(2) } for n in [1, 2] key n { Text("under \(n)").margin(left: 40 * n) } }.frame(width: 120, height: 20)
}
.color(ink).fillWidth().fillHeight()
"#;

fn listing(
    mut page: HostPage,
    size: [f64; 2],
    steps: usize,
    listed: bool,
    rate: f64,
    mut act: impl FnMut(&mut HostPage, usize) + 'static,
) -> (Vec<u8>, usize, HostPage) {
    page.set_list_children(listed, true);
    let total = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let total_in = total.clone();
    let (pixels, page) = run_capture(
        page,
        size,
        steps,
        rate,
        None,
        move |page, step| {
            total_in.set(total_in.get() + page.listed_children());
            act(page, step);
        },
        |_| {},
    );
    let count = total.get() + page.listed_children();
    (pixels, count, page)
}

fn nest(steps: usize, motion: f64, listed: bool) -> (Vec<u8>, usize) {
    let size = [220., 320.];
    let source = format!("meta structuralAnimation = {motion}\n{NEST_SOURCE}");
    let page = HostPage::open(&source, size, 1., &[("rows", rows_value(9, None))]);
    let (pixels, count, _) = listing(page, size, steps, listed, 20., move |page, step| match step {
        1 if motion == 0. => page.hover([30., 40.]),
        3 => page.set("wide", flag(true)),
        5 => page.set("rows", rows_value(12, Some(2))),
        7 => page.set("wide", flag(false)),
        9 => page.set_animated(0.1, "rows", rows_value(6, None)),
        13 => page.set("ink", text("accent")),
        15 => page.set("shown", flag(false)),
        17 => page.set("shown", flag(true)),
        _ => {}
    });
    (pixels, count)
}

#[test]
fn listed_children_look_like_walked_ones() {
    let _guard = exclusive();
    let mut pictures: HashSet<Vec<u8>> = HashSet::new();
    for motion in [0., 0.2] {
        for steps in [1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 16, 17, 18, 20] {
            let listed = nest(steps, motion, true);
            let walked = nest(steps, motion, false);
            assert_eq!(listed.0, walked.0, "motion {motion} step {steps}");
            assert!(listed.1 > 0);
            assert_eq!(walked.1, 0);
            pictures.insert(listed.0);
        }
    }
    assert!(pictures.len() > 10);
}

struct Dice(u64);

impl Dice {
    fn next(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

fn random_views(random: &mut Dice, depth: usize) -> String {
    let count = 1 + random.next(3);
    (0..count)
        .map(|_| {
            let flag = format!("f{}", random.next(3));
            let changes = [
                format!(".zIndex({flag} ? 2 : 0)"),
                format!(".hidden({flag})"),
                format!(".opacity({flag} ? 0.4 : 1)"),
                format!(".scale({flag} ? 0.7 : 1)"),
                format!(".hidden({flag}).opacity(f0 ? 0.4 : 1)"),
                String::new(),
                String::new(),
                String::new(),
            ];
            let change = &changes[random.next(8)];
            match if depth == 0 { 6 } else { random.next(7) } {
                0 => {
                    let a = random_views(random, depth - 1);
                    let b = random_views(random, depth - 1);
                    format!("if {flag} {{ {a} }} else {{ {b} }}")
                }
                1 => format!("for n in items key n {{ {} }}", random_views(random, depth - 1)),
                2 => format!("if {flag} {{ {} }}", random_views(random, depth - 1)),
                3 => {
                    let containers = ["VStack", "HStack", "ZStack", "ViewThatFits"];
                    let kind = containers[random.next(4)];
                    format!("{kind} {{ {} }}{change}", random_views(random, depth - 1))
                }
                4 => format!("ScrollView {{ VStack {{ {} }} }}.frame(width: 150, height: 60)", random_views(random, depth - 1)),
                _ => {
                    let t = format!("Text(\"t{}\").font(size: 11)", random.next(90));
                    let r = format!("Rect().fill(\"accent\").frame(width: {}, height: 9)", 5 + random.next(30));
                    let leaf = [t, r];
                    format!("{}{change}", leaf[random.next(2)])
                }
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn listed_children_of_random_views_look_like_walked_ones() {
    let _guard = exclusive();
    let mut random = Dice(0xC0FFEE);
    let size = [240., 260.];
    for index in 0..60 {
        let prefix = if index % 2 == 0 { "meta structuralAnimation = 0.15\n" } else { "" };
        let body = random_views(&mut random, 4);
        let source = format!(
            "{prefix}state f0 = false\nstate f1 = true\nstate f2 = false\nstate items = [1, 2]\nVStack(spacing: 2) {{\n{body}\n}}.fillWidth().fillHeight()"
        );
        let changes: Vec<(usize, f64)> = (0..5)
            .map(|_| (random.next(6), [0., 0.15][random.next(2)]))
            .collect();
        let pictures: Vec<Vec<u8>> = [true, false]
            .into_iter()
            .map(|listed| {
                let mut page = HostPage::open(&source, size, 1., &[]);
                page.set_list_children(listed, true);
                let changes = changes.clone();
                run_capture(
                    page,
                    size,
                    changes.len(),
                    20.,
                    None,
                    move |page, step| {
                        let (what, animation) = changes[step];
                        if what < 3 {
                            page.set_animated(animation, &format!("f{what}"), flag(step % 2 == 0));
                        } else if what == 3 {
                            page.set_animated(animation, "items", numbers(0..=step as i64));
                        }
                    },
                    |_| {},
                )
                .0
            })
            .collect();
        assert_eq!(pictures[0], pictures[1], "{source}");
    }
}

fn section_rows(count: usize, is_head: impl Fn(usize) -> bool) -> Vec<u8> {
    let items: Vec<Vec<u8>> = (0..count)
        .map(|i| record(&[("id", int(i as i64)), ("head", flag(is_head(i)))]))
        .collect();
    list(&items)
}

fn sections(
    source: &str,
    rows: Vec<u8>,
    steps: usize,
    listed: bool,
    act: impl FnMut(&mut HostPage, usize) + 'static,
) -> (Vec<u8>, usize) {
    let size = [200., 220.];
    let page = HostPage::open(source, size, 1., &[("rows", rows)]);
    let (pixels, count, _) = listing(page, size, steps, listed, 60., act);
    (pixels, count)
}

#[test]
fn a_list_with_a_pinned_header_goes_through_its_rows_once() {
    let _guard = exclusive();
    let row = r#"if row.head { Rect().fill("red").frame(width: 150, height: 24).sticky() } else { Rect().fill("accent").frame(width: 190, height: 30) }"#;
    let source = format!("state rows = []\nScrollView {{ List(spacing: 2) {{ for row in rows key row.id {{ {row} }} }} }}.fillWidth().fillHeight()");
    let scroll = |page: &mut HostPage, _: usize| page.scroll([100., 100.], 0., -17., true);
    for steps in [1, 6, 9] {
        let earlier = sections(&source, section_rows(60, |i| i % 6 == 0), steps, true, scroll);
        let listed = sections(&source, section_rows(60, |i| i % 6 == 0), steps + 1, true, scroll);
        let walked = sections(&source, section_rows(60, |i| i % 6 == 0), steps + 1, false, scroll);
        assert_eq!(listed.1 - earlier.1, 2);
        assert_eq!(walked.1, 0);
        assert_eq!(listed.0, walked.0);
        assert_ne!(listed.0, earlier.0);
    }
}

#[test]
fn listed_rows_with_pinned_headers_look_like_walked_ones() {
    let _guard = exclusive();
    let mut random = Dice(0xFACADE);
    let head = r#"HStack { Text("head \(row.id)").font(size: 11) }.frame(width: 90, height: 26).background(row.id % 2 == 0 ? "red" : "accent").opacity(0.7).margin(bottom: -8)"#;
    let body = r#"HStack { Text("row \(row.id)").font(size: 11) }.frame(width: 80, height: 34).background(row.id % 2 == 0 ? "surface" : "highlight").margin(top: -5)"#;
    let kinds = [
        format!("if row.head {{ {head}.sticky() }} else {{ {body} }}"),
        format!("if row.head {{ {head}.sticky() }}\n{body}"),
        format!("{body}\nif row.head {{ if wide {{ {head}.sticky() }} else {{ {head}.sticky(\"fixed\") }} }}"),
        format!("if row.head {{ {head}.sticky()\n{head}.sticky(wide)\n{body} }} else {{ {body}.zIndex(wide ? row.id % 3 : 0) }}"),
        format!("if row.head {{ {head}.sticky() }}\n{body}.zIndex(row.id % 4 == 1 ? 1 : 0)"),
        format!("if row.head {{ {head}.sticky().hidden(wide) }} else {{ for part in [1, 2] key part {{ {body} }} }}"),
        format!("let shown = row.head && !wide\nif shown {{ {head}.sticky() }} else {{ {body}.hidden(wide && row.id % 4 == 1) }}"),
    ];
    let mut pictures: HashSet<Vec<u8>> = HashSet::new();
    for index in 0..98 {
        let list_kind = ["List(spacing: 0)", "LazyGrid(columns: 2, spacing: 0)"][(index / kinds.len()) % 2];
        let every = 3 + random.next(6);
        let tail_kind = &kinds[random.next(kinds.len())];
        let tail = match (index / 14) % 3 {
            0 => String::new(),
            1 => r#"Rect().fill("accent").frame(width: 60, height: 500)"#.to_string(),
            _ => format!("for row in rows key row.id {{ {tail_kind} }}"),
        };
        let source = format!(
            "state rows = []\nstate wide = false\nScrollView {{ {list_kind} {{ if wide {{ Text(\"above\") }}\nfor row in rows key row.id {{ {} }}\n{tail} }} }}.fillWidth().fillHeight()",
            kinds[index % kinds.len()]
        );
        let change_count = 4 + random.next(8);
        let changes: Vec<(usize, usize)> = (0..change_count).map(|_| (random.next(8), random.next(160))).collect();
        let shown: Vec<(Vec<u8>, usize)> = [true, false]
            .into_iter()
            .map(|listed| {
                let changes = changes.clone();
                sections(&source, section_rows(40, |i| i % every == 0), changes.len(), listed, move |page, step| {
                    let (what, much) = changes[step];
                    match what {
                        0 => page.set("wide", flag(much % 2 == 0)),
                        1 => page.set("rows", section_rows(30 + much % 9, |i| i % every == much % 3)),
                        2 => page.hover([40., much as f64]),
                        _ => page.scroll([100., 100.], 0., if what == 3 { much as f64 } else { -(much as f64) }, true),
                    }
                })
            })
            .collect();
        assert_eq!(shown[0].0, shown[1].0, "{source} {changes:?}");
        assert!(shown[0].1 > 0);
        pictures.insert(shown[0].0.clone());
    }
    assert!(pictures.len() > 80);
}

#[test]
fn overlapping_rows_of_a_lazy_list_keep_their_order() {
    let _guard = exclusive();
    let source = r#"
state rows = []
ScrollView {
    HStack(alignment: .firstBaseline) {
        Text("a")
        List { for row in rows key row.id { Text(row.title).frame(width: 150, height: 40).background(row.id % 2 == 0 ? "red" : "accent").margin(top: -12) } }.frame(maxHeight: .infinity)
    }
}.fillWidth().fillHeight()
"#;
    let size = [240., 220.];
    let rows = rows_value(400, None);
    for steps in [1, 6, 7, 8, 9, 11, 14, 20] {
        let shown: Vec<(Vec<u8>, Vec<bool>)> = [true, false]
            .into_iter()
            .map(|listed| {
                let page = HostPage::open(source, size, 1., &[("rows", rows.clone())]);
                let (picture, count, page) = listing(page, size, steps, listed, 60., |page, step| {
                    page.scroll([100., 100.], 0., if step < 6 { -1300. } else { 110. }, true);
                });
                assert_eq!(count > 0, listed);
                let places: Vec<u32> = loom_bridge::with_page_snapshot(page.id, |s| {
                    let tree = &s.layout.layout.tree;
                    let items = s.session.instances();
                    let list_el = (0..items.len())
                        .filter_map(|at| s.layout.element(at))
                        .find(|&e| tree.is_lazy(e) && tree.is_live(e))
                        .unwrap();
                    tree.children(list_el)
                        .iter()
                        .filter_map(|&child| {
                            let inst = s.layout.instance(child)?;
                            items.get(inst as usize)?.row_index
                        })
                        .collect()
                })
                .unwrap();
                assert!(places.len() > 5);
                assert!(places.len() < 400);
                let mut sorted = places.clone();
                sorted.sort();
                assert_eq!(places, sorted, "step {steps}");
                let rendered = page.observe(&[text("renderedRows")]);
                let mut r = Reader(&rendered);
                let mut all_rows: Vec<(u32, [f64; 4])> = Vec::new();
                while !r.0.is_empty() {
                    let _node = r.count().unwrap();
                    let idx = r.count().unwrap() as u32;
                    r.skip_value().unwrap();
                    let frame = [
                        r.number().unwrap(),
                        r.number().unwrap(),
                        r.number().unwrap(),
                        r.number().unwrap(),
                    ];
                    all_rows.push((idx, frame));
                }
                let mut covers = Vec::new();
                let mut y = 10.0;
                while y < 200.0 {
                    let under: Vec<u32> = all_rows
                        .iter()
                        .filter(|(_, f)| 100. >= f[0] && 100. < f[0] + f[2] && y >= f[1] && y < f[1] + f[3])
                        .map(|(idx, _)| *idx)
                        .collect();
                    if under.len() > 1 {
                        let hit = page.observe(&[text("renderedRows"), vec![0], int(0), num(0.), num(100.), num(y)]);
                        let mut hr = Reader(&hit);
                        let _node = hr.count().unwrap();
                        let top = hr.count().unwrap() as u32;
                        let rev_sorted = under.iter().rev().copied().collect::<Vec<_>>();
                        let mut desc = under.clone();
                        desc.sort_by(|a, b| b.cmp(a));
                        covers.push(rev_sorted == desc && top == desc[0]);
                    }
                    y += 7.0;
                }
                (picture, covers)
            })
            .collect();
        assert_eq!(shown[0].0, shown[1].0, "step {steps}");
        assert!(!shown[0].1.is_empty());
        assert!(!shown[0].1.contains(&false), "step {steps}");
    }
}

fn slide(places: &[[f64; 2]], width: f64, scale: f64, reuses: bool) -> (Vec<u8>, Vec<usize>) {
    let size = [200., 180.];
    let window_source = format!(
        "state x = 0\nstate y = 0\nZStack(alignment: .topLeading) {{ Media(\"child\").frame(width: {width}, height: 180).offset(x: x, y: y) }}.fillWidth().fillHeight()"
    );
    let child_source = r#"
ScrollView {
    List(spacing: 2) {
        for i in range(0, 9) key i {
            HStack(spacing: 6) { Rect().fill("accent").frame(width: 30, height: 14); Text("Song"); Spacer(); Text("no. " + i); Rect().fill("red").frame(width: 12, height: 14) }.padding(3).fillWidth()
        }
    }
}
"#;
    let mut window = HostPage::open(&window_source, size, scale, &[("x", num(places[0][0])), ("y", num(places[0][1]))]);
    let mut child = HostPage::open(child_source, [width, 180.], scale, &[]);
    window.set_list_children(true, reuses);
    child.set_list_children(true, reuses);
    window.child = Some((Box::new(child), "child"));
    let places = places.to_vec();
    let counts = std::rc::Rc::new(RefCell::new(Vec::new()));
    let counts_in = counts.clone();
    let counts_end = counts.clone();
    let (pixels, _) = run_capture(
        window,
        size,
        places.len() - 1,
        60.,
        None,
        move |page, step| {
            counts_in.borrow_mut().push(page.child.as_ref().unwrap().0.replayed_rows());
            let next = places[step + 1];
            page.set_many(&[("x", num(next[0])), ("y", num(next[1]))]);
        },
        move |page| {
            counts_end.borrow_mut().push(page.child.as_ref().unwrap().0.replayed_rows());
        },
    );
    let counts = counts.borrow();
    let replays = counts.windows(2).map(|w| w[1] - w[0]).collect();
    (pixels, replays)
}

#[test]
fn rows_of_a_document_that_slides_past_the_edge_of_the_window() {
    let _guard = exclusive();
    let ways: Vec<Vec<[f64; 2]>> = vec![
        [190., 190., 150., 90., 30., 0., 0.].into_iter().map(|x| [x, 0.]).collect(),
        [-190., -190., -110., -40., 0., 0.].into_iter().map(|x| [x, 0.]).collect(),
        [0., 0., -60., -170., -170., -60., 0.].into_iter().map(|x| [x, 0.]).collect(),
        [170., 170., 95., 20., 0., 0.].into_iter().map(|y| [0., y]).collect(),
        [-171., -171., -88., -9., 0., 0.].into_iter().map(|y| [0., y]).collect(),
    ];
    for way in &ways {
        for count in 2..=way.len() {
            for scale in [1.0, 2.0] {
                let places = &way[..count];
                let painted = slide(places, 200., scale, false);
                let replayed = slide(places, 200., scale, true);
                assert_eq!(replayed.0, painted.0, "{places:?} at {scale}x");
            }
        }
    }
}

#[test]
fn rows_of_a_document_that_moves_inside_the_window_are_copied() {
    let _guard = exclusive();
    let places: Vec<[f64; 2]> = [0., 0., 10., 30., 60., 80.].into_iter().map(|x| [x, 0.]).collect();
    let painted = slide(&places, 120., 2., false);
    let replayed = slide(&places, 120., 2., true);
    assert_eq!(replayed.0, painted.0);
    assert!(*replayed.1[1..].iter().min().unwrap() > 5);
}

#[test]
fn a_child_past_the_window_comes_back_with_its_row() {
    let _guard = exclusive();
    let spacer = "Spacer().frame(width: 10, height: 34)";
    for child in [
        r#"Rect().fill("red").frame(width: 30, height: 12)"#,
        r#"Rect().fill("linear 0 #ff0000 #0000ff").frame(width: 30, height: 12)"#,
        r#"Circle().fill("accent").frame(width: 12, height: 12)"#,
        r#"Text("below")"#,
        r#"Rect().fill("red").border("accent", width: 2).frame(width: 30, height: 12).mask("circle")"#,
    ] {
        let row = format!("{spacer} {child}");
        let painted = scrolled(&row, 30, -2., 1., "", false);
        let replayed = scrolled(&row, 30, -2., 1., "", true);
        assert!(replayed.1 > 0, "{child}");
        assert_eq!(replayed.0, painted.0, "{child}");
    }
    let shimmer = format!(r#"{spacer} Rect().fill("red").frame(width: 30, height: 12).mask("shimmer")"#);
    assert_eq!(
        scrolled(&shimmer, 30, -2., 1., "", true).0,
        scrolled(&shimmer, 30, -2., 1., "", false).0
    );
}

#[test]
fn rows_on_half_pixels_stay_in_place_when_they_scroll() {
    let _guard = exclusive();
    for scale in [1.25, 1.5, 1.75] {
        for row in [
            r#"Rect().fill("red").frame(width: 30, height: 12)"#,
            r#"Text("boxed").background("accent")"#,
            "Divider()",
            r#"Text("line").underline()"#,
        ] {
            for dy in [-2.0, -7.0, -11.3] {
                let painted = scrolled(row, 21, dy, scale, "", false);
                let replayed = scrolled(row, 21, dy, scale, "", true);
                assert!(replayed.1 > 0, "{row}");
                assert_eq!(replayed.0, painted.0, "{row} by {dy} at {scale}x");
            }
        }
    }
}

#[test]
fn replacing_an_atlas_image_with_the_same_id_updates_the_row() {
    let _guard = exclusive();
    let source = r#"
VStack(spacing: 0) {
    for item in [1, 2] key item {
        HStack {
            MetalView("atlas", instances: [["x": 8, "y": 8, "width": 16, "height": 16]],
                      textures: [["asset": "icon"]]).frame(width: 16, height: 16)
        }
    }
}
"#;
    let size = [16., 32.];
    let icon = |reusing: bool, replacing: bool| {
        let _images = install_images(ActiveImage::Hosted);
        let id = media::loom_image_create();
        let red = [255u8, 0, 0, 255];
        assert!(media::loom_image_push(id, 1, 1, Some((&red[..]).into())));
        IMAGES.with_borrow_mut(|bank| {
            bank.hosted = id;
        });
        let mut page = HostPage::open(source, size, 1., &[]);
        page.set_list_children(true, reusing);
        run_capture(
            page,
            size,
            usize::from(replacing),
            60.,
            None,
            move |_, _| {
                let blue = [0u8, 0, 255, 255];
                assert!(media::loom_image_push(id, 1, 1, Some((&blue[..]).into())));
            },
            |_| {},
        )
        .0
    };
    let updated = icon(false, true);
    assert_ne!(icon(false, false), updated);
    assert_eq!(icon(true, true), updated);
}

#[test]
fn a_growing_text_shows_its_newest_letters_between_replayed_rows() {
    let _guard = exclusive();
    const WORDS: [&str; 12] = [
        "The answer ",
        "begins",
        " with a plain sentence",
        ", goes on in a caf",
        "e",
        "\u{301}",
        " and ",
        "ends",
        " \u{1F469}",
        "\u{200D}",
        "\u{1F469}",
        ".",
    ];
    let source = r#"
state rows = []
ScrollView {
    VStack(spacing: 6) {
        for row in rows key row.id { HStack(spacing: 8) { Circle().fill("accent").frame(width: 28, height: 28) Text(spans: row.spans).font(size: 13) }.padding(4) }
    }
}
.fillWidth().fillHeight()
"#;
    fn rows_for(count: usize) -> Vec<u8> {
        let items: Vec<Vec<u8>> = (0..8)
            .map(|i| {
                let take = if i == 1 { count } else { 2 }.min(WORDS.len());
                let spans: Vec<Vec<u8>> = WORDS[..take]
                    .iter()
                    .enumerate()
                    .map(|(index, &word)| {
                        if index % 2 == 1 {
                            record(&[("text", text(word)), ("weight", text("bold"))])
                        } else {
                            record(&[("text", text(word))])
                        }
                    })
                    .collect();
                record(&[("id", int(i as i64)), ("spans", list(&spans))])
            })
            .collect();
        list(&items)
    }
    let run_feed = |steps: usize, reuses: bool, first: usize| {
        let size = [260., 300.];
        let mut page = HostPage::open(source, size, 2., &[("rows", rows_for(first))]);
        page.set_list_children(true, reuses);
        let (pixels, page) = run_capture(
            page,
            size,
            steps,
            60.,
            None,
            move |page, step| {
                if step % 3 == 0 {
                    page.set("rows", rows_for(first.max(2 + step / 3)));
                }
            },
            |_| {},
        );
        (pixels, page.replayed_rows())
    };
    let mut pictures: HashSet<Vec<u8>> = HashSet::new();
    for steps in (4..=32).step_by(4) {
        let painted = run_feed(steps, false, 1);
        let replayed = run_feed(steps, true, 1);
        assert_eq!(painted.1, 0);
        assert!(replayed.1 > 0);
        assert_eq!(replayed.0, painted.0, "step {steps}");
        assert_eq!(replayed.0, run_feed(steps, true, 2 + (steps - 1) / 3).0, "step {steps}");
        pictures.insert(replayed.0);
    }
    assert_eq!(pictures.len(), 8);
}

#[test]
fn selecting_either_side_of_a_soft_wrap_is_read_back_on_that_line() {
    use super::runtime_render::{Capture, Input, NativePage};
    let _guard = exclusive();
    let size = [200., 120.];
    let mut page = HostPage::open(
        r#"state note = ""
        VStack { TextField("Note", text: $note).lineLimit(9).id("note").frame(width: 100) }"#,
        size, 1., &[("note", text(&"one two three four five six ".repeat(5)))],
    );
    let mut capture = Capture::open(size[0] as f32, size[1] as f32, 1.).unwrap();
    let mut native = NativePage::default();
    let mut previous = None;
    let mut wrap = 0;
    for step in 0..5 {
        page.frame((step + 1) as f64);
        loom_bridge::with_painted_page(page.id, |s| {
            let scene = native.proof_scene(&s).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        }).unwrap();

        let bytes = page.observe(&[text("accessIn"), flag(false), num(0.), num(0.), num(size[0]), num(size[1]), list(&[])]);
        let mut told = Reader(&bytes);
        let revision = told.whole().unwrap() as u64;
        let count = told.count().unwrap();
        told.take(count).unwrap();
        let len = told.count().unwrap();
        let mut runs = Reader(told.take(len).unwrap());
        assert_eq!(runs.count(), Some(0));
        runs.take(3 * 4).unwrap();
        assert_eq!(runs.count().unwrap() & 4, 0);
        let letters = runs.count().unwrap();
        let words = runs.count().unwrap();
        runs.take(2 * letters + words).unwrap();
        assert_eq!(runs.count(), Some(1));
        if step == 1 { wrap = letters; }
        if let Some(previous) = previous {
            assert_eq!(told.byte(), Some(1));
            assert_eq!(std::array::from_fn::<_, 4, _>(|_| told.count().unwrap()), previous);
        }
        let cases = [[0, 0, 0, 0], [0, 1, 0, wrap], [1, 0, 1, 0], [0, wrap, 0, wrap]];
        let Some(&choice) = cases.get(step) else { break };
        let [a, b, c, d] = choice;
        let identity = loom_bridge::with_page_snapshot(page.id, |s| {
            let at = s.layout.unique_instance(s.session, "note", None).unwrap()[0].unwrap();
            s.session.instances()[at as usize].identity.0 as i64
        }).unwrap();
        let args = list(&[int(identity), flag(false), int(8), vec![0], text(&format!("{a} {b} {c} {d}")),
            int(0), int(0), num(size[0]), num(size[1]), num(0.)]);
        let packet = [b"LPI1".as_slice(), &args].concat();
        read_answer(loom_bridge::loom_page_accessibility_action(page.id, revision, 0, 14, packet.as_ptr(), packet.len()));
        previous = Some(choice);
        page.needs_render = true;
    }
}

#[test]
fn rows_with_an_icon_are_copied_like_rows_without_one() {
    let _guard = exclusive();
    let plain = "Rect().frame(width: 24, height: 24)";
    let still = shelf(plain, ActiveImage::Absent, 6, false, true, |_, _| {}).1;
    let scrolled = shelf(plain, ActiveImage::Absent, 6, true, true, |_, _| {}).1;
    assert!(still > 0);
    assert!(scrolled > 0);
    let single = crate::desktop::glass::loom_glass_supported();
    for (icon, active, copies_at_rest, copies_while_scrolling) in [
        ("leaf", ActiveImage::Leaf, single, false),
        ("nothing", ActiveImage::Absent, true, true),
        ("avatar:Ann Lee", ActiveImage::Absent, true, true),
    ] {
        let picture = format!("Image(\"{icon}\").color(\"accent\").frame(width: 24, height: 24)");
        for scrolls in [false, true] {
            let painted = shelf(&picture, active, 6, scrolls, false, |_, _| {});
            let copied = shelf(&picture, active, 6, scrolls, true, |_, _| {});
            assert_eq!(painted.1, 0);
            let wanted = match scrolls {
                true if copies_while_scrolling => scrolled,
                false if copies_at_rest => still,
                _ => 0,
            };
            assert_eq!(copied.1, wanted, "{icon}, scrolls: {scrolls}");
            assert_eq!(copied.0, painted.0, "{icon}, scrolls: {scrolls}");
        }
    }
}

#[test]
fn an_icon_turned_with_depth_is_painted_in_every_frame() {
    let _guard = exclusive();
    let icon = "Image(\"leaf\").color(\"accent\").frame(width: 24, height: 24)";
    let deep = format!("{icon}{DEEP}");
    for scrolls in [false, true] {
        let painted = shelf(&deep, ActiveImage::Leaf, 6, scrolls, false, |_, _| {});
        let shown = shelf(&deep, ActiveImage::Leaf, 6, scrolls, true, |_, _| {});
        assert_eq!(shown.1, 0);
        assert_eq!(shown.0, painted.0, "scrolls: {scrolls}");
        assert_ne!(shown.0, shelf(icon, ActiveImage::Leaf, 6, scrolls, true, |_, _| {}).0);
    }
}

#[test]
fn rows_cut_by_the_edge_replay_in_their_place() {
    let _guard = exclusive();
    let source = r#"
        state rows = []
        state tall = 205
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 4) {
                    for row in rows key row {
                        HStack(spacing: 6) {
                            Rect().fill(row % 2 == 0 ? "accent" : "red").frame(width: 20, height: 40)
                            if row == 1 { Image("icon.unknown").frame(width: 16, height: 16) }
                            if row % 3 == 0 { ZStack { Rect().fill("green").frame(width: 64, height: 32) }.frame(width: 40, height: 40).cornerRadius(9).clip() }
                            if row == 2 { Circle().fill("green").frame(width: 16, height: 16).offset(x: 100, y: 100) }
                            VStack(alignment: "leading", spacing: 2) { for line in [1, 2, 3] key line { Text("Line \(line)").font(size: 10) } }
                        }.padding(4).background("surface").cornerRadius(7).shadow(color: "text", radius: 6, opacity: 0.5)
                    }
                }
            }.fillWidth().frame(height: tall)
        }.fillWidth().fillHeight()
    "#;
    let act = |step: usize, page: &mut HostPage| scroll_at_edge(step, page, -80.4);
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut steps = vec![3, 5, 6, 7, 10, 11, 14, 15];
        if scale == 1.0 || scale == 2.0 {
            steps.extend([18, 19, 22]);
        }
        compare(source, &steps, scale, act);
    }
    let replays = play(source, 22, 2., true, act).1;
    assert_eq!(replays[2], 6);
    assert!(replays[5] < 6);
    assert_eq!([replays[9], replays[12], replays[21]], [0, 6, 7]);
}

#[test]
fn rows_with_masks_and_raised_children_are_copied_like_plain_ones() {
    let _guard = exclusive();
    let whole = [RAISED, r#"Rect().fill("red").frame(width: 40, height: 20).mask("")"#];
    let cut = [
        r#"Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).mask("circle")"#,
        r#"Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).offset(x: 6).mask("capsule")"#,
        r#"HStack { Rect().fill("red").frame(width: 20, height: 20).mask(image: "still") Rect().fill("red").border("accent", width: 3).frame(width: 20, height: 20).mask(image: "still") }"#,
        r#"HStack { Text("12").font(size: 10) }.frame(width: 40, height: 20).glass(radius: 10, tint: "accent", border: false, shadow: false, look: "baked")"#,
    ];
    for scale in [1.0, 2.0] {
        for steps in [2, 8, 13, 24] {
            let plain = messages(r#"Rect().fill("red").frame(width: 40, height: 20)"#, steps, scale, 0..0, true);
            for (part, is_whole) in whole.iter().map(|part| (part, true)).chain(cut.iter().map(|part| (part, false))) {
                let painted = messages(part, steps, scale, 0..0, false);
                let copied = messages(part, steps, scale, 0..0, true);
                if is_whole {
                    assert_eq!(copied.1, plain.1, "{part} step {steps}");
                }
                assert!(copied.1 > 0, "{part} step {steps}");
                assert_eq!(copied.0, painted.0, "{part} step {steps} at {scale}x");
            }
        }
    }
}
