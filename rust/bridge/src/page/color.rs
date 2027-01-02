use super::{
    LoomBridgeAnswer, bytes,
    input::{integer, list, number, packet, text},
};
use loom_runtime::{
    display::{blend_color, from_hsb, hsb, mixed_hsb, srgb_gray, standard_colors},
    environment::{Adjustment, Blend, Color, hsl},
    session::Input,
};
use std::io::{self, Write};

fn encode(out: &mut impl Write, color: &Color<'_>) -> io::Result<()> {
    match color {
        Color::Token(s) => {
            out.write_all(&[0])?;
            out.write_all(&(s.len() as u32).to_le_bytes())?;
            out.write_all(s.as_bytes())
        }
        Color::Rgba(value) => {
            out.write_all(&[1])?;
            out.write_all(&value.to_le_bytes())
        }
        Color::Pair(pair) => {
            out.write_all(&[2])?;
            encode(out, &pair.0)?;
            encode(out, &pair.1)
        }
        Color::Adjust(inner, kind, weight) => {
            out.write_all(&[match kind {
                Adjustment::Shade => 3,
                Adjustment::Opacity => 4,
                Adjustment::Fixed => 5,
            }])?;
            out.write_all(&weight.to_le_bytes())?;
            encode(out, inner)
        }
        Color::Mix(pair, kind, weight) => {
            out.write_all(&[match kind {
                Blend::Premultiplied => 6,
                Blend::Rgb => 7,
                Blend::Hsb => 8,
            }])?;
            out.write_all(&weight.to_le_bytes())?;
            encode(out, &pair.0)?;
            encode(out, &pair.1)
        }
    }
}

fn unpack<'a>(value: Input<'a>) -> Option<Color<'a>> {
    use Color::*;
    Some(match value {
        Input::Text(token) => Token(token),
        Input::Int(_) => Rgba(integer(value)?),
        Input::List([a, b]) => Pair(Box::new((unpack(*a)?, unpack(*b)?))),
        Input::List([op, a, n]) => Adjust(Box::new(unpack(*a)?), adjustment(*op)?, number(*n)?),
        Input::List([op, a, b, n]) => Mix(
            Box::new((unpack(*a)?, unpack(*b)?)),
            blend(*op)?,
            number(*n)?,
        ),
        _ => return None,
    })
}

fn adjustment(op: Input<'_>) -> Option<Adjustment> {
    match text(op)? {
        "shade" => Some(Adjustment::Shade),
        "alpha" => Some(Adjustment::Opacity),
        "fixed" => Some(Adjustment::Fixed),
        _ => None,
    }
}

fn blend(op: Input<'_>) -> Option<Blend> {
    match text(op)? {
        "mix" => Some(Blend::Premultiplied),
        "rgb" => Some(Blend::Rgb),
        "hsb" => Some(Blend::Hsb),
        _ => None,
    }
}

pub(crate) fn transform(_: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        packet(input, |args| {
            let result = match list(args)? {
                [color] => {
                    let mut text = String::new();
                    unpack(*color)?.write(&mut text);
                    return Some(text.into_bytes());
                }
                [Input::Text("rgbToHsb"), r, g, b] => {
                    return Some(hsb([number(*r)?, number(*g)?, number(*b)?, 1.0]).into_iter().flat_map(f64::to_le_bytes).collect());
                }
                [Input::Text("hsbToRgb"), h, s, v] => {
                    return Some(from_hsb([number(*h)?, number(*s)?, number(*v)?]).into_iter().flat_map(f64::to_le_bytes).collect());
                }
                [Input::Text("srgbGray"), g] => {
                    return Some(srgb_gray(number(*g)?).to_le_bytes().to_vec());
                }
                [Input::Text(op @ ("blendRGB" | "blendHSB" | "mixHSB")), r1, g1, b1, a1, r2, g2, b2, a2, t] => {
                    let from = [number(*r1)?, number(*g1)?, number(*b1)?, number(*a1)?];
                    let to = [number(*r2)?, number(*g2)?, number(*b2)?, number(*a2)?];
                    let t = number(*t)?;
                    let mixed = match *op {
                        "blendRGB" => blend_color(from, to, Blend::Rgb, t),
                        "blendHSB" => blend_color(from, to, Blend::Hsb, t),
                        _ => mixed_hsb(from, to, t),
                    };
                    return Some(mixed.into_iter().flat_map(f64::to_le_bytes).collect());
                }
                [Input::Text("defaults"), Input::Bool(dark)] => {
                    let entries = standard_colors(*dark);
                    let mut out = Vec::with_capacity(4 + entries.len() * 20);
                    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
                    for (name, rgba) in entries {
                        out.extend_from_slice(&(name.len() as u32).to_le_bytes());
                        out.extend_from_slice(name.as_bytes());
                        out.extend_from_slice(&rgba.to_le_bytes());
                    }
                    return Some(out);
                }
                [Input::Text("hex"), Input::Text(s)] => {
                    let digits = s.strip_prefix('#')?;
                    if !matches!(digits.len(), 6 | 8) || !digits.as_bytes()[0].is_ascii_hexdigit() {
                        return None;
                    }
                    Color::Rgba(Color::packed(digits)?)
                }
                [Input::Text("operand"), Input::Text("clear" | "none")] => Color::Rgba(0),
                [Input::Text("color" | "operand"), Input::Text(s)] => Color::parse(s)?,
                [op, a, n] => unpack(*a)?.adjust(adjustment(*op)?, number(*n)?)?,
                [op, a, b, n] => unpack(*a)?.blend(unpack(*b)?, blend(*op)?, number(*n)?)?,
                [op, h, s, l, a] if text(*op)? == "hsl" => {
                    Color::Rgba(hsl(number(*h)?, number(*s)?, number(*l)?, number(*a)?))
                }
                _ => return None,
            };
            let mut out = Vec::new();
            encode(&mut out, &result).ok()?;
            Some(out)
        })
    })
}
