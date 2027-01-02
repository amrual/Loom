use super::{MAXIMUM_PIXELS, encoded, pixels, png, reader::Bitmap, write_bitmap};

const RED: [u8; 4] = [232, 12, 69, 255];
const BLUE: [u8; 4] = [5, 103, 255, 255];

fn dib(header: usize, width: i32, height: i32, bits: u16, used: u32, table: &[[u8; 4]], rows: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; header];
    bytes[..4].copy_from_slice(&(header as u32).to_le_bytes());
    bytes[4..8].copy_from_slice(&width.to_le_bytes());
    bytes[8..12].copy_from_slice(&height.to_le_bytes());
    bytes[12..14].copy_from_slice(&1u16.to_le_bytes());
    bytes[14..16].copy_from_slice(&bits.to_le_bytes());
    bytes[32..36].copy_from_slice(&used.to_le_bytes());
    for &[r, g, b, _] in table {
        bytes.extend_from_slice(&[b, g, r, 123]);
    }
    bytes.extend_from_slice(rows);
    bytes
}

fn rgba(bytes: &[u8]) -> Option<Vec<u8>> {
    Some(Bitmap::new(bytes, 1000)?.premultiplied_rgba())
}

#[test]
fn packed_rows_are_msb_first_and_padding_is_not_a_color() {
    for (depth, row1, row2) in [
        (1, [0b0101_1111, 222, 222, 222], [0b1011_1111, 222, 222, 222]),
        (4, [0x01, 0x0F, 222, 222], [0x10, 0x1F, 222, 222]),
        (8, [0, 1, 0, 222], [1, 0, 1, 222]),
    ] {
        for header in [40, 108, 124] {
            for height in [2i32, -2] {
                let rows = if height > 0 { [row2, row1] } else { [row1, row2] }.concat();
                let b = dib(header, 3, height, depth, 2, &[RED, BLUE], &rows);
                assert_eq!(rgba(&b), Some([RED, BLUE, RED, BLUE, RED, BLUE].concat()));
            }
        }
    }
}

#[test]
fn zero_count_means_full_table_and_palette_255_is_not_alpha() {
    for bits in [1u16, 4, 8] {
        let mut colors = vec![RED; 1 << bits];
        *colors.last_mut().unwrap() = BLUE;
        let b = dib(40, 1, 1, bits, 0, &colors, &[255; 4]);
        assert_eq!(rgba(&b), Some(BLUE.to_vec()));
    }
}

#[test]
fn scaled_indexed_pixels_are_averaged_after_applying_the_palette() {
    let b = dib(40, 2, -2, 4, 2, &[RED, BLUE], &[0x01, 255, 255, 255, 0x10, 255, 255, 255]);
    let image = Bitmap::new(&b, 1).unwrap();
    assert_eq!((image.width, image.height), (1, 1));
    assert_eq!(image.premultiplied_rgba(), [119, 58, 162, 255]);
}

#[test]
fn no_partial_picture_for_incomplete_palettes_rows_or_invalid_indices() {
    assert!(rgba(&dib(40, 1, 1, 4, 0, &[RED, BLUE], &[0; 4])).is_none());
    assert!(rgba(&dib(40, 1, 1, 1, 3, &[RED, BLUE, RED], &[0; 4])).is_none());
    let good = dib(40, 1, 1, 8, 1, &[RED], &[0; 4]);
    for end in 0..good.len() {
        assert!(rgba(&good[..end]).is_none());
    }
    for (bits, rows) in [(1, [128, 0, 0, 0]), (4, [16, 0, 0, 0]), (8, [1, 0, 0, 0])] {
        assert!(rgba(&dib(40, 1, 1, bits, 1, &[RED], &rows)).is_none());
    }
    for compression in [1u32, 2, 3, 6] {
        let mut b = good.clone();
        b[16..20].copy_from_slice(&compression.to_le_bytes());
        assert!(rgba(&b).is_none());
    }
}

#[test]
fn packed_source_is_bounded_even_when_the_destination_is_small() {
    let rows = vec![0u8; 1024 * 4097];
    let accepted = dib(40, 8192, 4096, 1, 0, &[RED, BLUE], &rows[..1024 * 4096]);
    assert!(Bitmap::new(&accepted, 1).is_some());
    let over = dib(40, 8192, 4097, 1, 0, &[RED, BLUE], &rows);
    assert!(Bitmap::new(&over, 1).is_none());
}

fn plain(size: usize, width: i32, height: i32, bits: u32, compression: u32, masks: &[u32], rows: &[u8]) -> Vec<u8> {
    let words = [&[size as u32, width as u32, height as u32, 1 | bits << 16, compression, 0, 0, 0, 0, 0][..], masks].concat();
    let mut bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    bytes.resize(size.max(bytes.len()), 0);
    bytes.extend_from_slice(rows);
    bytes
}

fn converted(bytes: &[u8]) -> Option<Vec<u8>> {
    png(bytes, MAXIMUM_PIXELS)
}

#[test]
fn a_bitmap_is_written_bottom_up_as_bgra_from_sliced_pixels() {
    let bytes = [222, 173, 190, 255, 42, 10, 255, 32, 64, 128, 128, 6, 5, 4, 0, 1, 0, 1, 1, 239];
    let premultiplied = &bytes[3..19];
    let mut expected = plain(40, 2, 2, 32, 0, &[], &[]);
    expected[20..24].copy_from_slice(&16u32.to_le_bytes());
    expected.extend_from_slice(&[0, 0, 0, 0, 255, 0, 255, 1, 10, 42, 255, 255, 255, 128, 64, 128]);
    assert_eq!(write_bitmap(2, 2, premultiplied), Some(expected));
    assert_eq!(write_bitmap(2, 2, &premultiplied[..15]), None);
}

#[test]
fn a_bitmap_keeps_its_rows_in_order_across_batches() {
    let (width, height) = (255usize, 65usize);
    let (mut premultiplied, mut expected) = (Vec::new(), Vec::new());
    for row in 0..height {
        for column in 0..width {
            premultiplied.extend_from_slice(&[row as u8, 30, column as u8, 255]);
            expected.extend_from_slice(&[column as u8, 30, (height - 1 - row) as u8, 255]);
        }
    }
    let bitmap = write_bitmap(width, height, &premultiplied).unwrap();
    assert_eq!(bitmap[40..], expected);
}

#[test]
fn opaque_32_bit_rows_bad_sizes_and_bad_masks() {
    let padded = plain(40, 2, -1, 32, 0, &[], &[10, 20, 30, 0, 40, 50, 60, 0]);
    assert_eq!(converted(&padded), encoded(2, 1, &[30, 20, 10, 255, 60, 50, 40, 255]));
    for (width, height, count) in [(100, 100, 4), (20_000, 20_000, 4), (4096, 4097, 0)] {
        let bitmap = [plain(40, width, height, 32, 0, &[], &[]), vec![0; count]].concat();
        assert_eq!(converted(&bitmap), None);
    }
    let bad = plain(56, 1, 1, 32, 3, &[0xff_0000, 0xff_0000, 0xff], &[0, 0, 0, 255]);
    assert_eq!(converted(&bad), None);
}

#[test]
fn a_bitmap_over_the_limit_is_halved_and_128_megabytes_are_the_most() {
    let bitmap = plain(40, 3, -2, 32, 0, &[], &[10, 20, 30, 0, 20, 30, 40, 0, 1, 1, 1, 0, 30, 40, 50, 0, 41, 50, 60, 0, 1, 1, 1, 0]);
    assert!(png(&bitmap, 6).is_some());
    assert_eq!(png(&bitmap, 6), converted(&bitmap));
    assert_eq!(png(&bitmap, 5), encoded(1, 1, &[45, 35, 25, 255]));
    let mut large = bitmap.clone();
    large.resize(128 << 20, 0);
    assert!(converted(&large).is_some());
    large.push(0);
    assert_eq!(converted(&large), None);
}

#[test]
fn malformed_headers_and_pixels_are_refused() {
    let bitmap = plain(40, 1, 1, 32, 0, &[], &[1, 2, 3, 255]);
    assert!(converted(&bitmap).is_some());
    assert_eq!(converted(&bitmap[..39]), None);
    assert_eq!(converted(&bitmap[..bitmap.len() - 1]), None);
    let cases: [(usize, u32); 10] =
        [(0, 41), (0, 124), (4, 0), (8, 0), (8, 0x8000_0000), (4, 8193), (12, 0x0020_0002), (12, 0x0030_0001), (16, 1), (32, 257)];
    for (offset, value) in cases {
        let mut bad = bitmap.clone();
        bad[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert_eq!(converted(&bad), None, "offset {offset}, value {value}");
    }
}

#[test]
fn alpha_bitfields_require_four_complete_disjoint_contiguous_masks() {
    let mut bitmap = plain(40, 1, 1, 32, 6, &[0xff, 0xff00, 0xff_0000, 0xff00_0000], &[200, 100, 50, 128]);
    assert!(converted(&bitmap).is_some());
    assert_eq!(converted(&bitmap), encoded(1, 1, &[100, 50, 25, 128]));
    assert_eq!(converted(&bitmap[..55]), None);
    assert_eq!(converted(&bitmap[..bitmap.len() - 1]), None);
    for (index, value) in [(40, 0), (40, 5), (52, 1), (55, 0), (55, 5), (14, 24)] {
        let mut bad = bitmap.clone();
        bad[index] = value;
        assert_eq!(converted(&bad), None, "index {index}, value {value}");
    }
    bitmap[16] = 3;
    assert_eq!(converted(&bitmap[..51]), None);
}

#[test]
fn a_translucent_bitmap_comes_back_and_40_byte_bitfields_are_read() {
    let translucent = [255, 0, 0, 255, 0, 128, 0, 128];
    let bitmap = write_bitmap(2, 1, &translucent).unwrap();
    assert_eq!(pixels(&bitmap, MAXIMUM_PIXELS), Some((2, 1, translucent.to_vec())));
    assert_eq!(converted(&bitmap), encoded(2, 1, &translucent));
    let fields = plain(40, 1, -1, 32, 3, &[0xff_0000, 0xff00, 0xff], &[10, 20, 30, 0]);
    assert!(converted(&fields).is_some());
    assert_eq!(converted(&fields), encoded(1, 1, &[30, 20, 10, 255]));
}

#[test]
fn an_alpha_mask_with_no_alpha_in_any_pixel_is_an_opaque_picture() {
    let masks = [0xff_0000, 0xff00, 0xff, 0xff00_0000];
    let rows = [10, 20, 30, 0, 40, 50, 60, 0];
    let (upper, lower) = ([30, 20, 10, 255], [60, 50, 40, 255]);
    for (header, compression) in [(124, 0), (124, 3), (108, 3), (56, 3)] {
        for (height, colors) in [(-2, [upper, lower]), (2, [lower, upper])] {
            let bitmap = plain(header, 1, height, 32, compression, &masks, &rows);
            assert_eq!(rgba(&bitmap), Some(colors.concat()), "{header} {compression} {height}");
        }
        let one = plain(header, 2, 1, 32, compression, &masks, &[10, 20, 30, 0, 40, 50, 60, 255]);
        assert_eq!(rgba(&one), Some([[0; 4], lower].concat()), "{header} {compression}");
    }
    let named = plain(40, 1, 1, 32, 6, &masks, &[10, 20, 30, 0]);
    assert_eq!(rgba(&named), Some(vec![0; 4]));
}

fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

#[test]
fn sixteen_bit_bitmaps_of_both_depths_are_read_in_both_row_orders() {
    let five = [0x7c00, 0x03e0, 0x001f];
    let six = [0xf800, 0x07e0, 0x001f];
    let upper = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255];
    let lower = [255, 255, 255, 255, 0, 0, 0, 255, 132, 132, 132, 255];
    let half = [255, 255, 255, 255, 0, 0, 0, 255, 132, 130, 132, 255];
    let rows_555 = [words(&[0x7c00, 0x03e0, 0x001f, 0xffff]), words(&[0x7fff, 0, 0x4210, 0xffff])];
    let rows_565 = [words(&[0xf800, 0x07e0, 0x001f, 0xffff]), words(&[0xffff, 0, 0x8410, 0xffff])];
    let cases: [(usize, u32, &[u32], &[Vec<u8>; 2], [u8; 12]); 8] = [
        (40, 0, &[], &rows_555, lower),
        (108, 0, &[], &rows_555, lower),
        (124, 0, &[], &rows_555, lower),
        (40, 3, &five, &rows_555, lower),
        (40, 3, &six, &rows_565, half),
        (52, 3, &six, &rows_565, half),
        (108, 3, &six, &rows_565, half),
        (124, 3, &six, &rows_565, half),
    ];
    for (header, compression, masks, [first, second], below) in cases {
        for (height, rows, colors) in [
            (-2, [first, second], [upper, below]),
            (2, [second, first], [upper, below]),
        ] {
            let bitmap = plain(header, 3, height, 16, compression, masks, &[rows[0].clone(), rows[1].clone()].concat());
            assert_eq!(rgba(&bitmap), Some(colors.concat()), "{header} {compression} {height}");
            assert_eq!(rgba(&bitmap[..bitmap.len() - 1]), None);
        }
    }
}

#[test]
fn sixteen_bit_alpha_masks_and_sizes_keep_their_limits() {
    let masks = [0x7c00, 0x03e0, 0x001f, 0x8000];
    let opaque = plain(124, 2, 1, 16, 3, &masks, &words(&[0x7c00, 0x001f]));
    assert_eq!(rgba(&opaque), Some(vec![255, 0, 0, 255, 0, 0, 255, 255]));
    let clear = plain(124, 2, 1, 16, 3, &masks, &words(&[0x7c00, 0x801f]));
    assert_eq!(rgba(&clear), Some(vec![0, 0, 0, 0, 0, 0, 255, 255]));
    let padded = plain(124, 1, 1, 16, 3, &masks, &words(&[0x7c00, 0xffff]));
    assert_eq!(rgba(&padded), Some(vec![255, 0, 0, 255]));
    let small = plain(40, 2, -2, 16, 0, &[], &words(&[0x7c00, 0x001f, 0x7c00, 0x001f]));
    assert_eq!(Bitmap::new(&small, 1).map(|image| image.premultiplied_rgba()), Some(vec![128, 0, 128, 255]));
    for bad in [
        [0, 0x07e0, 0x001f],
        [0xf800, 0xf800, 0x001f],
        [0xa800, 0x07e0, 0x001f],
        [0x1_f800, 0x07e0, 0x001f],
    ] {
        assert_eq!(rgba(&plain(40, 1, 1, 16, 3, &bad, &[0; 4])), None, "{bad:?}");
    }
    let high = [0x7c00, 0x03e0, 0x001f, 0x1_0000];
    assert_eq!(rgba(&plain(124, 1, 1, 16, 3, &high, &[0; 4])), None);
    assert_eq!(rgba(&plain(40, 1, 1, 16, 6, &masks, &[0; 4])), None);
    assert_eq!(rgba(&plain(40, 1, 1, 16, 1, &[], &[0; 4])), None);
    assert_eq!(rgba(&plain(40, 20_000, 20_000, 16, 0, &[], &[0; 4])), None);
}
