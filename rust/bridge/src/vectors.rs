#![forbid(unsafe_code)]

use crate::{DONE, FAILED, LoomBridgeAnswer, REFUSED, REFUSED_ANSWER, bytes};
use loom_render::{Frame, vector::fit};
use loom_vectors::{
    table::{TableIndex, scaling_of_svg},
    text_path::{Cluster, TextPath},
    vector::{Limits, Picture, word_digest},
};

pub(crate) fn scaling(text: Option<Vec<u8>>) -> LoomBridgeAnswer {
    bytes(|| Some(vec![scaling_of_svg(str::from_utf8(&text?).ok()?)? as u8]))
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct LoomVectorPlan {
    pub(crate) samples: LoomBridgeAnswer,
    pub(crate) frames: usize,
    pub(crate) layouts: usize,
    pub(crate) carried: f64,
    pub(crate) duration: f64,
    pub(crate) state: u32,
}

pub(crate) fn plan(
    path: TextPath,
    clusters: &[Cluster],
    animate: bool,
    carried: f64,
) -> LoomVectorPlan {
    let plan = path.plan(clusters, animate, carried);
    let frames = plan.animation.as_ref().map_or(0, |a| a.steps.len());
    let total = clusters.len() + frames;
    let mut out = Vec::with_capacity(4 + total * 32);
    out.extend_from_slice(&(total as u32).to_le_bytes());
    let mut push = |point: [f64; 2], angle: f64, time: f64| {
        for v in [point[0], point[1], angle, time] {
            out.extend_from_slice(&v.to_le_bytes());
        }
    };
    let duration = plan.animation.as_ref().map_or(0.0, |a| a.duration);
    if let Some(animation) = plan.animation {
        for (place, time) in plan.places.into_iter().zip(animation.offsets) {
            push(place.point, place.angle, time);
        }
        let count = (frames - 1) as f64;
        for (i, step) in animation.steps.into_iter().enumerate() {
            push(step.point, step.angle, i as f64 / count);
        }
    } else {
        for place in plan.places {
            push(place.point, place.angle, 0.0);
        }
    }
    let samples = bytes(|| Some(out));
    LoomVectorPlan {
        samples,
        frames,
        layouts: 0,
        carried: plan.carried,
        duration,
        state: samples.state,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct LoomVectorPoint {
    pub(crate) x: f64,
    pub(crate) y: f64,
}

fn error(message: String) -> LoomBridgeAnswer {
    let mut answer = bytes(|| Some(message.into_bytes()));
    if answer.state == DONE {
        answer.reason = 1;
    }
    answer
}

pub(crate) fn table_open(input: Option<&[u8]>) -> LoomBridgeAnswer {
    let Some(input) = input else {
        return REFUSED_ANSWER;
    };
    match TableIndex::open(input) {
        Ok(index) => LoomBridgeAnswer { length: index.len(), ..LoomBridgeAnswer::empty(DONE) },
        Err(message) => error(message),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LoomVectorRead {
    refusal: LoomBridgeAnswer,
    position: usize,
    digest: u64,
    scale: [f64; 2],
    origin: [f64; 2],
    width: f32,
    height: f32,
    solid_color: u32,
    state: u32,
}

impl LoomVectorRead {
    pub(crate) fn failed() -> Self {
        Self {
            state: FAILED,
            ..Self::default()
        }
    }
}

pub(crate) fn open(
    input: &[u8],
    start: usize,
    limits: &Limits,
    is_checked: bool,
) -> LoomVectorRead {
    let mut position = start;
    let read = if is_checked {
        Picture::read(input, &mut position, limits)
    } else {
        Picture::read_unchecked(input, &mut position, limits)
    };
    match read {
        Ok(picture) => {
            let size = Frame {
                width: picture.width.into(),
                height: picture.height.into(),
                ..Frame::default()
            };
            let place = fit(&picture, size);
            LoomVectorRead {
                position,
                digest: word_digest(&input[start..position]),
                scale: [place.a, place.d],
                origin: [place.tx, place.ty],
                width: picture.width,
                height: picture.height,
                solid_color: picture.solid_color().unwrap_or(0),
                state: DONE,
                ..LoomVectorRead::default()
            }
        }
        Err(refusal) => LoomVectorRead {
            refusal: bytes(|| Some(refusal.message.into_owned().into_bytes())),
            position: refusal.offset,
            state: REFUSED,
            ..LoomVectorRead::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find;
    use loom_vectors::{
        vector::{Clip, Gradient, Node, Paint},
        vector_effect::{VectorEffect, VectorShadow},
    };

    #[test]
    fn the_path_buffer_holds_the_letters_then_the_whole_turn() {
        let path = TextPath {
            rect: loom_vectors::geometry::Rect {
                x: 0.0,
                y: 0.0,
                width: 4.0,
                height: 4.0,
            },
            radius: 0.0,
            offset: 0.0,
            speed: 2.0,
            inset: 0.0,
            copies: 8,
        };
        let letters = [Cluster {
            distance: 0.0,
            copy: 7,
        }];
        let result = plan(path, &letters, true, 0.0);
        assert_eq!((result.state, result.frames, result.duration), (DONE, 9, 8.0));
        let raw = find::<Vec<u8>>(result.samples.id).unwrap();
        assert!(crate::free(result.samples.id));
        let count = u32::from_le_bytes(raw[..4].try_into().unwrap()) as usize;
        assert_eq!(count, 10);
        let sample = |i: usize| -> [f64; 4] {
            std::array::from_fn(|j| {
                let at = 4 + i * 32 + j * 8;
                f64::from_le_bytes(raw[at..at + 8].try_into().unwrap())
            })
        };
        assert_eq!((sample(0)[1], sample(0)[3]), (2.0, 7.0));
        assert_eq!((sample(1)[3], sample(9)[3]), (0.0, 1.0));
    }

    #[test]
    fn path_frames_match_the_animated_and_stationary_tracks() {
        let rect = loom_vectors::geometry::Rect {
            x: 2.,
            y: -4.,
            width: 100.,
            height: 50.,
        };
        for speed in [0., 100.] {
            let input = TextPath {
                rect,
                radius: 80.,
                offset: 0.,
                speed,
                inset: -3.,
                copies: 2,
            };
            for animated in [false, true] {
                let expected = input.plan(&[], animated, 12.).animation.map_or(0, |a| a.steps.len());
                let result = plan(input, &[], animated, 12.);
                assert_eq!(result.frames, expected);
                assert!(crate::free(result.samples.id));
            }
        }
    }

    fn drawing() -> Picture<'static> {
        let shape = Node {
            end: 1,
            verb_count: 2,
            stroke: Paint::Gradient(0),
            clip: 0,
            ..Node::default()
        };
        let group = Node {
            is_group: true,
            end: 2,
            effect: 0,
            ..Node::default()
        };
        Picture {
            width: 24.0,
            height: 36.0,
            view_box: [10.0, 20.0, 12.0, 12.0],
            verbs: vec![0, 1].into(),
            points: [1.0, 2.0, 20.0, 2.0].into_iter().collect(),
            transforms: [1.0, 0.0, 0.0, 1.0, 3.0, 4.0].into_iter().collect(),
            gradients: vec![Gradient {
                is_radial: false,
                is_user_space: true,
                spread: 1,
                transform: 0,
                coordinates: [0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
                stops: vec![(0.0, 0xff), (1.0, 0xff00_00ff)],
            }]
            .into(),
            clips: vec![Clip {
                is_user_space: true,
                transform: -1,
                start: 0,
                end: 1,
            }]
            .into(),
            effects: vec![VectorEffect {
                blur: 1.5,
                shadows: vec![VectorShadow {
                    dx: -2.0,
                    is_inner: true,
                    ..VectorShadow::default()
                }],
                ..VectorEffect::default()
            }]
            .into(),
            clip_nodes: vec![Node {
                stroke: Paint::None,
                clip: -1,
                ..shape
            }]
            .into(),
            nodes: vec![group, Node { end: 2, ..shape }].into(),
            ..Picture::default()
        }
    }

    fn refusal(bytes: &[u8], start: usize, limits: &Limits) -> (usize, String) {
        let read = open(bytes, start, limits, true);
        assert_eq!((read.state, read.refusal.reason), (REFUSED, 0));
        (read.position, String::from_utf8(take_answer(read.refusal)).unwrap())
    }

    #[test]
    fn a_picture_inside_other_bytes_answers_its_own_numbers() {
        let alone = drawing().encode();
        let bytes = [&[7; 3][..], &alone, &[9; 5]].concat();
        for is_checked in [false, true] {
            let read = open(&bytes, 3, &Limits::APP, is_checked);
            let expected = LoomVectorRead {
                position: 3 + alone.len(),
                digest: word_digest(&alone),
                scale: [2.0, 2.0],
                origin: [-20.0, -34.0],
                width: 24.0,
                height: 36.0,
                ..LoomVectorRead::default()
            };
            assert_eq!(read, expected);
        }
        let mut plain = drawing();
        plain.nodes.to_mut()[1].stroke = Paint::None;
        plain.nodes.to_mut()[1].fill = Paint::Color(0x1122_33ff);
        assert_eq!(open(&plain.encode(), 0, &Limits::APP, true).solid_color, 0x1122_33ff);
    }

    #[test]
    fn a_refused_picture_says_where_and_why() {
        let bytes = drawing().encode();
        let end = bytes.len();
        assert_eq!(refusal(&bytes[..end - 1], 0, &Limits::APP).1, "unexpected end");
        for start in [0, 1, usize::MAX] {
            assert_eq!(refusal(&[], start, &Limits::APP), (start, "unexpected end".into()));
        }
        assert_eq!(refusal(&bytes, end, &Limits::APP), (end, "unexpected end".into()));
        let few = Limits { max_nodes: 2, ..Limits::APP };
        assert_eq!(refusal(&bytes, 0, &few), (end, "vector: too many elements".into()));
        assert_eq!(open(&bytes, 0, &few, false).state, DONE);
    }

    fn take_answer(answer: LoomBridgeAnswer) -> Vec<u8> {
        assert_eq!(answer.state, DONE);
        if answer.id == 0 {
            assert_eq!(answer.length, 0);
            return Vec::new();
        }
        let kept = find::<Vec<u8>>(answer.id).unwrap();
        let data = kept.as_slice().to_vec();
        assert_eq!(data.len(), answer.length);
        assert!(crate::free(answer.id));
        data
    }

    #[test]
    fn vector_table_bridge_round_trips_and_refuses_bad_inputs() {
        use loom_vectors::table::{self, Entry, Scaling};
        let body_a = [1u8, 2, 3, 4];
        let body_b = [5u8, 6, 7];
        let encoded = table::encode(&[
            Entry { name: "z.icon", picture: &body_b, scaling: Scaling::Raster },
            Entry { name: "K", picture: &body_a, scaling: Scaling::Vector },
        ])
        .unwrap();

        let opened = table_open(Some(&encoded));
        assert_eq!((opened.state, opened.reason, opened.id, opened.length), (DONE, 0, 0, 2));

        let empty_encoded = table::encode(&[]).unwrap();
        let empty_open = table_open(Some(&empty_encoded));
        assert_eq!(
            (empty_open.state, empty_open.reason, empty_open.id, empty_open.length),
            (DONE, 0, 0, 0)
        );

        let bad_open = table_open(Some(b"LVT0\0\0\0\0"));
        assert_eq!((bad_open.state, bad_open.reason), (DONE, 1));
        assert_eq!(take_answer(bad_open), b"not a vector table");

        assert_eq!(table_open(None).state, crate::REFUSED);
    }
}
