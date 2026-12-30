pub fn read(recording: &[u8]) -> String {
    let source = b"537e068e70cd95efd4447fa1bd9fedec1e26929f\n";
    let payload = recording.strip_prefix(source).expect("MotionReference revision");
    let (size, compressed) = payload.split_at(4);
    let size = u32::from_le_bytes(size.try_into().unwrap()) as usize;
    assert!(size <= 256 * 1024);
    let bytes = loom_wire_bytes::inflate_zlib(compressed, size).expect("MotionReference recording");
    String::from_utf8(bytes).expect("MotionReference text")
}
