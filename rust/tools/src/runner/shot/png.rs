pub(super) use loom_wire_bytes::encode_png as encode;

#[test]
fn stores_straight_rgba_for_a_premultiplied_pixel() {
    let png = encode(1, 1, &[32, 64, 96, 128]).unwrap();
    let decoded = loom_wire_bytes::decode_png(&png).unwrap();
    assert_eq!(decoded.pixels, [191, 128, 64, 128]);
}
