#![forbid(unsafe_code)]

mod base64;
mod checksum;
mod copy;
mod deflate;
mod inflate;
mod png;
pub use png::{Decoded, decode as decode_png, encode as encode_png, encode_rows as encode_png_rows};
pub mod json;
pub mod sha256;
mod xxhash64;
mod zstandard;

pub use base64::{decode as decode_base64, decode_into as decode_base64_into, encode as encode_base64};
pub use checksum::{adler32, crc32};
pub use inflate::{
    InflateBounds, InflateScratch, InflateStatus, Inflated, ROOM, raw as inflate_raw,
    raw_bounded as inflate_raw_bounded, raw_bounded_into as inflate_raw_bounded_into,
    raw_into as inflate_raw_into, zlib as inflate_zlib, zlib_into as inflate_zlib_into,
};
pub use xxhash64::digest as xxhash64;
pub use zstandard::{frames as decode_zstandard, frames_into as decode_zstandard_into};
