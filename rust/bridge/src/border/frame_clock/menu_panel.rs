use super::super::{ControlRect, Number, guard, lend, lend_mut, overlaps};
use loom_motion::{
    Rect,
    menu::PanelLayout,
    menu_growth::{Frame, Grown, Growth, Plan},
};
use loom_runtime::{model::Value, session::packet};

impl Number for Rect {}
impl Number for Frame {}

fn plan(bytes: &[u8]) -> Option<Plan> {
    packet::value(bytes, |values, value| {
        let Value::Record(id) = value else {
            return None;
        };
        let (names, fields) = values.record(id).ok()?;
        let field = |name| {
            names
                .iter()
                .position(|&id| values.string(id).is_ok_and(|own| own == name))
                .map(|at| fields[at])
        };
        let Value::List(rows) = field("frames")? else {
            return None;
        };
        let rows = values.list(rows).ok()?.iter().map(|&row| {
            let Value::List(row) = row else { return None };
            let row: [Value; 4] = values.list(row).ok()?.try_into().ok()?;
            let [x, y, opacity, fade] = row.map(|value| values.double(value));
            Some([x?, y?, opacity?, fade?])
        });
        Plan::new(rows.collect::<Option<_>>()?, values.double(field("band")?)?)
    })?
}

control_calls! {
    fn loom_menu_layout(bounds:Rect,body:ControlRect,collapsed:ControlRect,radius:f64,glass:bool,hosts:bool,dark:bool) -> PanelLayout = PanelLayout::default(),
        PanelLayout::new(bounds, body.optional(), collapsed.optional(), radius, glass, hosts, dark);
    fn loom_menu_reveal(growth:Growth,reveal:*const u8,size:usize,frames:*mut Frame,room:usize) -> Grown = Grown::default(), {
        if overlaps(reveal, size, frames, room) {
            return Grown::default();
        }
        lend(reveal, size, |reveal| lend_mut(frames, room, |room| {
            let (grown, frames) = growth.frames(&reveal.and_then(plan).unwrap_or_default());
            if let Some(room) = room.and_then(|room| room.get_mut(..frames.len())) {
                room.copy_from_slice(&frames);
            }
            grown
        }))
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_motion::{Point, Size};

    fn number(value: f64) -> Vec<u8> {
        [vec![4], value.to_le_bytes().to_vec()].concat()
    }

    fn list(items: impl ExactSizeIterator<Item = Vec<u8>>) -> Vec<u8> {
        let count = items.len() as u32;
        [
            vec![6],
            count.to_le_bytes().to_vec(),
            items.collect::<Vec<_>>().concat(),
        ]
        .concat()
    }

    fn record(fields: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let fields = fields.iter().flat_map(|(name, value)| {
            [
                (name.len() as u32).to_le_bytes().to_vec(),
                name.as_bytes().to_vec(),
                value.clone(),
            ]
        });
        [
            b"LPI1\x07\x02\0\0\0".to_vec(),
            fields.collect::<Vec<_>>().concat(),
        ]
        .concat()
    }

    fn rows(rows: &[&[f64]]) -> Vec<u8> {
        list(
            rows.iter()
                .map(|row| list(row.iter().map(|&value| number(value)))),
        )
    }

    const GROWTH: Growth = Growth {
        shape: Rect::new(0., 0., 80., 60.),
        size: Size {
            width: 80.,
            height: 60.,
        },
        anchor: Point { x: 0., y: 60. },
        position: Point { x: 0.5, y: 0.5 },
        scale: 1.,
        radius: 12.,
        seconds: 0.25,
        flipped: false,
        glass: false,
        strip: false,
    };

    #[test]
    fn a_document_gives_the_rows_and_the_band_of_a_growing_menu() {
        let (first, last): (&[f64], &[f64]) = (&[0.25, 0.5, 0.75, 0.125], &[1.; 4]);
        let expected = Plan::new(vec![[0.25, 0.5, 0.75, 0.125], [1.; 4]], 0.25);
        assert!(expected.is_some());
        assert_eq!(
            plan(&record(&[
                ("band", number(0.25)),
                ("frames", rows(&[first, last]))
            ])),
            expected
        );
        for wrong in [
            record(&[
                ("band", number(0.25)),
                ("frames", rows(&[&first[..3], last])),
            ]),
            record(&[("band", number(0.25)), ("frames", rows(&[last, first]))]),
            record(&[("band", number(1.5)), ("frames", rows(&[first, last]))]),
            record(&[("band", number(0.25)), ("rows", rows(&[first, last]))]),
            record(&[
                ("band", number(0.25)),
                ("frames", list([number(1.), number(1.)].into_iter())),
            ]),
            Vec::new(),
        ] {
            assert_eq!(plan(&wrong), None);
        }
    }

    #[test]
    fn a_growing_menu_writes_its_frames_only_where_all_of_them_fit() {
        let bytes = record(&[
            ("band", number(0.)),
            ("frames", rows(&[&[0.5; 4], &[1.; 4]])),
        ]);
        let mut frames = [Frame::default(); 3];
        let room = frames.as_mut_ptr();
        assert_eq!(
            loom_menu_reveal(GROWTH, bytes.as_ptr(), bytes.len(), room, 1).count,
            2
        );
        assert_eq!(frames[0], Frame::default());
        assert_eq!(
            loom_menu_reveal(GROWTH, bytes.as_ptr(), bytes.len(), room, 3).count,
            2
        );
        assert_eq!(
            [frames[0].opacity, frames[1].opacity, frames[2].opacity],
            [0.5, 1., 0.]
        );
        assert_eq!(
            loom_menu_reveal(GROWTH, room.cast(), 8, room, 3),
            Grown::default()
        );
        assert_eq!(
            loom_menu_reveal(GROWTH, bytes.as_ptr(), 0, room, 0).count,
            31
        );
    }
}
