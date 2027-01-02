use super::super::{loom_image_close_lottie, loom_image_open_lottie, tests::exclusive};
use super::*;
use crate::desktop::runtime_render::resources::DecodedPicture;

fn solid(side: u32) -> DecodedPicture {
    DecodedPicture::rgba(side, side, &vec![255; side as usize * side as usize * 4]).unwrap()
}

fn nearest(samples: &mut Samples, id: u32, side: u32) -> u32 {
    samples.picture(id, Sampling::Nearest, [side as f64; 2])
}

#[test]
fn derived_images_live_only_as_long_as_their_own_cache() {
    let _guard = exclusive();
    let image = DecodedPicture::rgba(
        2,
        2,
        &[0, 255, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 255, 0, 255],
    )
    .unwrap();
    let id = image.handle().unwrap();
    let original = copy(id, [2, 2]).unwrap();
    for (kind, size) in [
        (Sampling::Linear, [2, 2]),
        (Sampling::Nearest, [7, 5]),
        (Sampling::Trilinear, [1, 1]),
    ] {
        let resolve = |cache: &mut Samples| {
            if kind == Sampling::Linear {
                cache.gray(id).unwrap()
            } else {
                cache.picture(id, kind, size.map(|v| v as f64))
            }
        };
        let mut kept = Samples::default();
        let a = resolve(&mut kept);
        assert_ne!(a, id);
        let expected = copy(a, size).unwrap();
        let mut temp = Samples::default();
        let b = resolve(&mut temp);
        assert_ne!(b, id);
        assert_ne!(a, b);
        assert_eq!(b, resolve(&mut temp));
        assert_eq!(Some(&expected), copy(b, size).as_ref());
        drop(temp);
        assert!(copy(b, size).is_none());
        assert_eq!(copy(a, size), Some(expected));
        assert_eq!(a, resolve(&mut kept));
        drop(kept);
        assert!(copy(a, size).is_none());
        assert_eq!(copy(id, [2, 2]).unwrap(), original);
    }
}

#[test]
fn grayscale_follows_new_pixels_in_a_reused_image_slot() {
    let _guard = exclusive();
    let mut samples = Samples::default();
    let gray = |samples: &mut Samples, id| copy(samples.gray(id).unwrap(), [1, 1]).unwrap();
    let black = [0, 0, 0, 255];
    let first = still::loom_image_derive(black.as_slice().into(), 1, None);
    assert_eq!(gray(&mut samples, first.id), black);
    still::loom_image_close_derived(first);

    samples.begin_frame();
    let white = [255; 4];
    let second = still::loom_image_derive(white.as_slice().into(), 1, None);
    assert_eq!(second.id, first.id);
    assert_eq!(gray(&mut samples, second.id), white);
    still::loom_image_close_derived(second);
}

#[test]
fn nearest_keeps_two_sizes_per_source() {
    let _guard = exclusive();
    let a = solid(8);
    let b = solid(6);
    let id = a.handle().unwrap();
    let other = b.handle().unwrap();
    let mut samples = Samples::default();
    let mut seen = Vec::new();
    for side in 9..=40 {
        samples.begin_frame();
        let handle = nearest(&mut samples, id, side);
        assert_ne!(handle, id);
        assert_eq!(loom_image_width(handle), side);
        seen.push(handle);
        samples.picture(other, Sampling::Nearest, [side as f64, (side + 1) as f64]);
        assert!(samples.entries[&id].nearest.len() <= 3);
        samples.begin_frame();
        for source in [id, other] {
            assert!(samples.entries[&source].nearest.len() <= 2);
        }
        if seen.len() > 2 {
            assert_eq!(loom_image_width(seen[seen.len() - 3]), 0);
        }
    }
    assert_eq!(samples.entries.len(), 2);
    assert_eq!(samples.entries[&id].nearest.len(), 2);
    assert_eq!(samples.entries[&other].nearest.len(), 2);
    for &h in seen.iter().rev().take(2) {
        assert_ne!(loom_image_width(h), 0);
    }
    assert_eq!(nearest(&mut samples, id, 40), *seen.last().unwrap());
}

#[test]
fn sizes_in_the_current_frame_remain_available() {
    let _guard = exclusive();
    let source = solid(8);
    let id = source.handle().unwrap();
    let mut samples = Samples::default();
    samples.begin_frame();
    let first = nearest(&mut samples, id, 40);
    samples.begin_frame();
    let shown = [10, 40, 20, 30, 40, 25].map(|side| nearest(&mut samples, id, side));
    assert_eq!(first, shown[1]);
    assert_eq!(first, shown[4]);
    for h in shown {
        assert_ne!(loom_image_width(h), 0);
    }
    assert_eq!(samples.entries[&id].nearest.len(), 5);
    samples.begin_frame();
    assert_eq!(samples.entries[&id].nearest.len(), 2);
    for i in [5, 4] {
        assert_ne!(loom_image_width(shown[i]), 0);
    }
    for i in [0, 2, 3] {
        assert_eq!(loom_image_width(shown[i]), 0);
    }
}

#[test]
fn discarded_samples_close_on_the_next_frame_or_cache_release() {
    let _guard = exclusive();
    let source = solid(8);
    let id = source.handle().unwrap();
    let mut samples = Samples::default();
    samples.begin_frame();
    let a = samples.picture(id, Sampling::Nearest, [13., 11.]);
    let b = samples.picture(id, Sampling::Trilinear, [4., 4.]);
    assert_eq!(dimensions(a), [13, 11]);
    assert_eq!(dimensions(b), [4, 4]);
    samples.discard(id);
    samples.discard(id);
    assert!(samples.entries.is_empty());
    assert_eq!(dimensions(a), [13, 11]);
    assert_eq!(dimensions(b), [4, 4]);
    samples.begin_frame();
    assert_eq!(
        [
            loom_image_width(a),
            loom_image_width(b),
            loom_image_width(id)
        ],
        [0, 0, 8]
    );
    let first = nearest(&mut samples, id, 10);
    for size in [11, 12] {
        samples.begin_frame();
        nearest(&mut samples, id, size);
    }
    assert_eq!(loom_image_width(first), 10);
    drop(samples);
    assert_eq!(loom_image_width(first), 0);
    assert_eq!(loom_image_width(id), 8);
}

#[test]
fn dropping_the_cache_closes_pending_evictions_without_closing_the_source() {
    let _guard = exclusive();
    let source = solid(8);
    let id = source.handle().unwrap();
    let mut samples = Samples::default();
    samples.begin_frame();
    let first = nearest(&mut samples, id, 11);
    let second = nearest(&mut samples, id, 13);
    samples.begin_frame();
    let third = nearest(&mut samples, id, 15);
    assert_eq!(samples.entries[&id].nearest.len(), 2);
    assert_eq!(loom_image_width(first), 11);
    assert_eq!(loom_image_width(second), 13);
    assert_eq!(loom_image_width(third), 15);
    drop(samples);
    assert_eq!(loom_image_width(first), 0);
    assert_eq!(loom_image_width(id), 8);
}

#[test]
fn registered_lottie_is_requested_once_per_owner_and_revision() {
    use super::super::{LottieRequest, loom_image_lottie_exists};
    let _guard = exclusive();
    let json = br#"{"v":"5.7.4","fr":24,"ip":0,"op":1,"w":8,"h":8,"layers":[]}"#;
    let key = b"preview".as_slice();
    let mut request = LottieRequest { owner: 1, action: 1, ..LottieRequest::default() };
    assert_eq!(loom_image_open_lottie(None, key.into(), Some(&mut request)).id, 0);
    assert!(!request.upload);
    request.revision = 1;
    request.length = json.len();
    assert_eq!(loom_image_open_lottie(None, key.into(), Some(&mut request)).id, 0);
    assert!(request.upload);
    let first = loom_image_open_lottie(Some(json.as_slice().into()), key.into(), Some(&mut request));
    assert!(loom_image_lottie_exists(first));
    assert_eq!(loom_image_open_lottie(None, key.into(), Some(&mut request)).ticket, first.ticket);
    assert!(!request.upload);
    request.owner = 2;
    let other = loom_image_open_lottie(Some(json.as_slice().into()), key.into(), Some(&mut request));
    assert_ne!(other.ticket, first.ticket);
    request.revision = 2;
    assert_eq!(loom_image_open_lottie(None, key.into(), Some(&mut request)).id, 0);
    assert!(request.upload);
    assert!(!loom_image_lottie_exists(other));
    assert!(loom_image_lottie_exists(first));
    request.owner = 1;
    request.action = 2;
    loom_image_open_lottie(None, key.into(), Some(&mut request));
    assert!(request.removed);
    assert!(!loom_image_lottie_exists(first));
    loom_image_open_lottie(None, key.into(), Some(&mut request));
    assert!(!request.removed);
}

#[test]
fn a_sample_passes_its_pixels_to_the_store_without_copying_them() {
    let _guard = exclusive();
    let json = br#"{"v":"5.7.4","fr":24,"ip":0,"op":1,"w":8,"h":8,"layers":[]}"#;
    let source = loom_image_open_lottie(Some(json.as_slice().into()), [].as_slice().into(), None);
    assert_ne!(source.id, 0);
    for ticket in [None, Some(source)] {
        let pair = [17, 35, 64, 128, 0, 0, 0, 0];
        let pixels = pair.repeat(512 * 512 / 2);
        let data = pixels.as_ptr();
        let image = make(pixels, 512, ticket).unwrap();
        let id = image.live().unwrap();
        STORE.with_borrow(|s| {
            let actual = s.items[id as usize - 1].pixels.as_ref().unwrap().bytes();
            assert_eq!(actual.len(), 512 * 512 * 4);
            assert!(actual.chunks_exact(8).all(|chunk| chunk == pair));
            assert_eq!(actual.as_ptr(), data);
        });
    }
    loom_image_close_lottie(source);
}

#[test]
fn closed_sample_does_not_close_the_next_registration_in_that_slot() {
    let _guard = exclusive();
    let json = br#"{"v":"5.7.4","fr":24,"ip":0,"op":1,"w":8,"h":8,"layers":[]}"#;
    let open = || loom_image_open_lottie(Some(json.as_slice().into()), [].as_slice().into(), None);
    let a = open();
    let b = open();
    assert_ne!(a.id, b.id);
    assert_ne!(a.id, 0);
    assert_ne!(b.id, 0);
    let pixels = [255u8; 64];
    let make = |image| still::lottie_sample(image, pixels.to_vec(), 4);
    let [x, y, z] = [a; 3].map(make);
    assert!(x != y && y != z && z != x);
    for id in [x, y, z] {
        assert_eq!(loom_image_width(id), 4);
    }
    hosted::loom_image_close(a.id);
    assert!(loom_image_lottie_exists(a));
    hosted::loom_image_close(x);
    assert_eq!(loom_image_width(x), 0);
    hosted::loom_image_close(x);
    for id in [y, z] {
        assert_eq!(loom_image_width(id), 4);
    }
    assert!(loom_image_lottie_exists(a));
    let [p, q] = [b; 2].map(make);
    assert_eq!(p, x);
    assert_ne!(p, q);
    loom_image_close_lottie(a);
    loom_image_close_lottie(a);
    assert!(!loom_image_lottie_exists(a));
    for id in [y, z] {
        assert_eq!(loom_image_width(id), 0);
    }
    assert!(loom_image_lottie_exists(b));
    for id in [p, q] {
        assert_eq!(loom_image_width(id), 4);
    }
    loom_image_close_lottie(b);
    assert!(!loom_image_lottie_exists(b));
    for id in [p, q] {
        assert_eq!(loom_image_width(id), 0);
    }
    let still = still::image_from(&pixels, 4);
    assert_eq!(loom_image_width(still), 4);
    for _ in 0..2 {
        hosted::loom_image_close(still);
        assert_eq!(loom_image_width(still), 0);
    }
}

#[cfg(feature = "capture")]
#[test]
fn sampled_pictures_preserve_edges_and_average_stripes() {
    use crate::desktop::runtime_render::{
        BoxShape, Capture, Command, DisplayList, Frame, Picture, Revision,
    };
    let _guard = exclusive();
    let pair = DecodedPicture::rgba(2, 1, &[0, 0, 0, 255, 255, 255, 255, 255]).unwrap();
    let colors: Vec<_> = (0..64 * 64)
        .flat_map(|x| {
            if x % 4 == 0 {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            }
        })
        .collect();
    let stripes = DecodedPicture::rgba(64, 64, &colors).unwrap();
    let mut samples = Samples::default();
    let mut shot = |picture: &DecodedPicture, sampling: Sampling, w: usize, h: usize| {
        let handle = samples.picture(picture.handle().unwrap(), sampling, [w as f64, h as f64]);
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: w as f64,
            height: h as f64,
        };
        let image = Picture {
            handle,
            time: 0.,
            shape: BoxShape {
                frame,
                ..Default::default()
            },
            image: frame,
            tint: None,
            opacity: 1.,
            grows: 1.,
        };
        let list = DisplayList {
            pictures: &[image],
            commands: &[Command::Picture(0)],
            ..Default::default()
        };
        let mut capture = Capture::open(w as f32, h as f32, 1.).unwrap();
        capture
            .render(
                Revision {
                    session: 1,
                    display: 1,
                    resources: 1,
                },
                list,
            )
            .unwrap()
            .unwrap()
    };
    let nearest = shot(&pair, Sampling::Nearest, 64, 32);
    let linear = shot(&pair, Sampling::Linear, 64, 32);
    assert_ne!(nearest, linear);
    assert_eq!(shot(&pair, Sampling::from("linear"), 64, 32), linear);
    assert_eq!(shot(&pair, Sampling::Trilinear, 64, 32), linear);
    for (x, _, pixel) in nearest.enumerate_pixels() {
        assert_eq!(pixel.0, if x < 32 { [0, 0, 0, 255] } else { [255; 4] });
    }
    let smooth = shot(&stripes, Sampling::Trilinear, 16, 16);
    assert_ne!(smooth, shot(&stripes, Sampling::Linear, 16, 16));
    assert!(smooth.pixels().all(|p| p.0 == [64, 64, 64, 255]));
    for (image, width) in [(&pair, 90), (&stripes, 30)] {
        let got: std::collections::HashSet<_> = shot(image, Sampling::Nearest, width, 30)
            .pixels()
            .map(|p| p.0)
            .collect();
        assert_eq!(
            got,
            std::collections::HashSet::from([[0, 0, 0, 255], [255; 4]])
        );
    }
}

#[test]
fn decoded_bitmap_handle_skips_padding_and_preserves_premultiplied_bgra() {
    use loom_render::picture::PictureBitmap;
    let _guard = exclusive();
    let bitmap = PictureBitmap::from_bgra(1, 2, 6, vec![1, 2, 3, 4, 99, 99, 4, 3, 2, 5, 99, 99]).unwrap();
    let image = DecodedPicture::from_bitmap(&bitmap).unwrap();
    let id = image.handle().unwrap();
    assert_eq!(copy(id, [1, 2]).unwrap(), [1, 2, 3, 4, 4, 3, 2, 5]);
    let blank = PictureBitmap::draw([1, 1], true, &[], &[], None).unwrap();
    image.replace_bitmap(&blank).unwrap();
    assert_eq!(image.handle().unwrap(), id);
    assert_eq!(copy(id, [1, 1]).unwrap(), [0, 0, 0, 255]);
}
