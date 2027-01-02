#![forbid(unsafe_code)]

use loom_svg::{Content, Limits, compile};

fn icon(source: &str) -> Content {
    compile(source, &Limits::SKIN_ICON).unwrap().vector
}

#[test]
fn mermaid_flowchart_keeps_the_node_and_its_border() {
    let exported = r#"<svg viewBox="0 0 60 114" style="--_mb:var(--mermaid-mainBkg,#f0f1fe);--_nb:var(--mermaid-nodeBorder,var(--_pb));--_pb:var(--mermaid-primaryBorderColor,#6a6fdc);--_sw:var(--mermaid-strokeWidth,2px)">
        <g transform="translate(30,20)"><rect x="-22" y="-12" width="44" height="24" fill="var(--_mb)" stroke="var(--_nb)" stroke-width="var(--_sw)"/></g></svg>"#;
    let painted = exported
        .replace("var(--_mb)", "#f0f1fe")
        .replace("var(--_nb)", "#6a6fdc")
        .replace("var(--_sw)", "2px");
    assert_eq!(icon(exported), icon(&painted));
}

#[test]
fn mermaid_quadrants_keep_their_relative_channel_offsets() {
    let exported = r#"<svg viewBox="0 0 500 500" style="--_q2f:var(--mermaid-quadrant2Fill,rgb(from #ececfe clamp(0, r + 5, 255) clamp(0, g + 5, 255) clamp(0, b + 5, 255) / alpha))">
        <rect x="5" y="5" width="245" height="245" fill="var(--_q2f)"/></svg>"#;
    assert_eq!(
        icon(exported),
        icon(&exported.replace("var(--_q2f)", "#f1f1ff"))
    );
}

#[test]
fn mermaid_active_tasks_keep_the_lighter_bar_over_the_section() {
    let exported = r#"<svg viewBox="0 0 1200 172" style="--_gab:var(--mermaid-activeTaskBkgColor,hsl(from var(--_p) h s clamp(0, l + 23, 100) / alpha));--_p:var(--mermaid-primaryColor,#cccccc)">
        <rect x="285" y="98" width="840" height="20" rx="3" ry="3" fill="var(--_gab)"/></svg>"#;
    assert_eq!(
        icon(exported),
        icon(&exported.replace("var(--_gab)", "#ffffff"))
    );
}

#[test]
fn drawio_adaptive_paints_keep_their_static_fallbacks() {
    let exported = r##"<svg viewBox="0 0 82 162"><g transform="translate(0.5,0.5)">
        <rect x="0" y="0" width="80" height="60" fill="#ffffff" stroke="#000000" pointer-events="all" style="fill: var(--ge-adaptive-bg, #ffffff); stroke: var(--ge-adaptive-fg, #000000);"/></g></svg>"##;
    let painted = exported
        .replace("var(--ge-adaptive-bg, #ffffff)", "#ffffff")
        .replace("var(--ge-adaptive-fg, #000000)", "#000000");
    assert_eq!(icon(exported), icon(&painted));
}

#[test]
fn mermaid_pie_slices_mix_the_series_color_with_the_background() {
    let exported = r#"<svg viewBox="0 0 524 450" style="--_pi1:var(--mermaid-pie1,color-mix(in srgb,var(--_bg) 50%,#e879f9));--_bg:var(--mermaid-background,#ffffff)">
        <g transform="translate(225,225)"><path d="M0,-185A185,185 0 0,1 160.21,92.5L0,0Z" fill="var(--_pi1)"/></g></svg>"#;
    assert_eq!(
        icon(exported),
        icon(&exported.replace("var(--_pi1)", "#f4bcfc"))
    );
}

#[test]
fn color_mix_accepts_functional_colors_and_fallbacks_with_commas_or_spaces() {
    for (mixed, expected) in [
        ("color-mix(in srgb, rgb(255, 0, 0) 50%, blue 50%)", "#800080"),
        ("color-mix(in srgb, var(--_bg) 50%, rgb(0, 0, 255))", "#8080ff"),
        ("color-mix(in srgb, rgb(255 0 0 / 100%) 50%, hsl(240, 100%, 50%) 50%)", "#800080"),
        ("color-mix(in srgb, var(--_missing, rgb(255, 0, 0)) 25%, #0000ff)", "#4000bf"),
    ] {
        let source = format!(
            r#"<svg viewBox="0 0 10 10" style="--_bg:#ffffff;--_mix:{mixed}"><rect width="10" height="10" fill="var(--_mix)"/></svg>"#
        );
        let plain = format!(
            r#"<svg viewBox="0 0 10 10" style="--_bg:#ffffff;--_mix:{mixed}"><rect width="10" height="10" fill="{expected}"/></svg>"#
        );
        assert_eq!(icon(&source), icon(&plain), "{mixed}");
    }
    for invalid in [
        "color-mix(in srgb, rgb(255, 0, 0) 50%, blue, green)",
        "color-mix(in srgb, rgb(255, 0, 0) 50% extra, blue)",
        "color-mix(in srgb, rgb(255, 0, 0, blue)",
    ] {
        let source = format!(
            r#"<svg viewBox="0 0 10 10" style="--_mix:{invalid}"><rect width="10" height="10" fill="var(--_mix)"/></svg>"#
        );
        assert!(icon(&source).nodes.is_empty(), "{invalid}");
    }
}

#[test]
fn relative_color_resolves_var_fallback_with_spaces_and_nested_calls() {
    for (expr, expected) in [
        (
            "hsl(from var(--missing, #cccccc) h s clamp(0, l + 23, 100) / alpha)",
            "#ffffff",
        ),
        (
            "rgb(from var(--missing, rgb(236, 236, 254)) clamp(0, r + 5, 255) clamp(0, g + 5, 255) clamp(0, b + 5, 255) / alpha)",
            "#f1f1ff",
        ),
        (
            "rgb(from var(--missing, hsl(240, 100%, 50%)) r g b)",
            "#0000ff",
        ),
        (
            "rgb(from var(--missing, #ff0000)\tr g b)",
            "#ff0000",
        ),
    ] {
        let source = format!(
            r#"<svg viewBox="0 0 10 10" style="--_c:{expr}"><rect width="10" height="10" fill="var(--_c)"/></svg>"#
        );
        let plain = format!(
            r#"<svg viewBox="0 0 10 10" style="--_c:{expr}"><rect width="10" height="10" fill="{expected}"/></svg>"#
        );
        assert_eq!(icon(&source), icon(&plain), "{expr}");
    }
    let missing_channels = r#"<svg viewBox="0 0 10 10" style="--_c:hsl(from var(--missing, #cccccc))"><rect width="10" height="10" fill="var(--_c)"/></svg>"#;
    assert!(icon(missing_channels).nodes.is_empty());
}

#[test]
fn color_mix_percentage_rejects_hexadecimal_and_trailing_decimal_point() {
    for invalid in [
        "color-mix(in srgb, red 0x32%, blue)",
        "color-mix(in srgb, red 0x1p5%, blue)",
        "color-mix(in srgb, red, blue 0x32%)",
        "color-mix(in srgb, red +0x32%, blue)",
        "color-mix(in srgb, red 50.%, blue)",
        "color-mix(in srgb, red, blue 0.%)",
        "color-mix(in srgb, red 5.e1%, blue)",
        "color-mix(in srgb, red 5.E1%, blue)",
    ] {
        let source = format!(
            r#"<svg viewBox="0 0 10 10" style="--_mix:{invalid}"><rect width="10" height="10" fill="var(--_mix)"/></svg>"#
        );
        assert!(icon(&source).nodes.is_empty(), "{invalid}");
    }
    for (mixed, expected) in [
        ("color-mix(in srgb, red 50.0%, blue)", "#800080"),
        ("color-mix(in srgb, red 5e1%, blue)", "#800080"),
        ("color-mix(in srgb, red 2.5e1%, blue)", "#4000bf"),
        ("color-mix(in srgb, red +25%, blue)", "#4000bf"),
        ("color-mix(in srgb, red .5%, blue)", "#0100fe"),
        ("color-mix(in srgb, red 0%, blue)", "#0000ff"),
        ("color-mix(in srgb, red 100%, blue)", "#ff0000"),
    ] {
        let source = format!(
            r#"<svg viewBox="0 0 10 10" style="--_mix:{mixed}"><rect width="10" height="10" fill="var(--_mix)"/></svg>"#
        );
        let plain = format!(
            r#"<svg viewBox="0 0 10 10" style="--_mix:{mixed}"><rect width="10" height="10" fill="{expected}"/></svg>"#
        );
        assert_eq!(icon(&source), icon(&plain), "{mixed}");
    }
}
