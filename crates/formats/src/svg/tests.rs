use super::*;

fn bounds(items: &[GraphicItem]) -> [f32; 4] {
    extent(items).unwrap_or([0.0; 4])
}

#[test]
fn shapes_come_back_in_a_unit_box_in_proportion() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 40"><rect x="0" y="0" width="80" height="40" fill="#ff0000"/></svg>"##;
    let items = icon_items(svg).unwrap();
    assert_eq!(items.len(), 1);
    let [x, y, w, h] = bounds(&items);
    assert!((x - 0.0).abs() < 1e-4 && (w - 1.0).abs() < 1e-4, "{x} {w}");
    assert!((y - 0.25).abs() < 1e-4 && (h - 0.5).abs() < 1e-4, "{y} {h}: centred and in proportion");
    assert!(matches!(&items[0], GraphicItem::Path { fill: Some(Rgb(255, 0, 0)), .. }));
}

#[test]
fn paths_transforms_classes_and_gradients_are_read() {
    let svg = br##"<svg viewBox="0 0 48 48">
      <defs>
        <style>.a{fill:#123456}.b, .c { fill: none; stroke: rgb(0, 255, 0); stroke-width: 2 }</style>
        <linearGradient id="g"><stop offset="0" stop-color="#000000"/><stop offset="1" style="stop-color:#ffffff"/></linearGradient>
        <path id="dot" d="M0 0h2v2h-2z"/>
      </defs>
      <g transform="translate(10 10) scale(2)">
        <path class="a" d="M0,0 L4,0 l0 4 H0 Z m1 1 c1 0 1 1 1 1 s1 1 1 1 q1 1 2 2 t1 1 a2 2 0 0 1 2 2 z"/>
      </g>
      <circle class="b" cx="24" cy="24" r="10"/>
      <rect width="48" height="48" fill="url(#g)" opacity="0.5"/>
      <use href="#dot" x="40" y="40" fill="#ff00ff"/>
      <text>words are left out</text>
      <rect width="10" height="10" fill="#000" style="display:none"/>
    </svg>"##;
    let items = icon_items(svg).unwrap();
    assert_eq!(items.len(), 4, "{items:#?}");
    let fills: Vec<Option<Rgb>> = items.iter().map(|i| if let GraphicItem::Path { fill, .. } = i { *fill } else { None }).collect();
    assert_eq!(fills[0], Some(Rgb(0x12, 0x34, 0x56)), "class rule");
    assert_eq!(fills[1], None, "stroked, not filled");
    assert!(matches!(&items[1], GraphicItem::Path { stroke: Some(Rgb(0, 255, 0)), .. }));
    // The gradient's mean grey, half seen over white.
    assert_eq!(fills[2], Some(Rgb(191, 191, 191)));
    assert_eq!(fills[3], Some(Rgb(255, 0, 255)), "use of a shape in defs");
    // The translated and scaled square sits at 10..18 of 48.
    if let GraphicItem::Path { segs, .. } = &items[0] {
        assert!(matches!(segs[0], PathSeg::Move(x, y) if (x - 10.0 / 48.0).abs() < 1e-4 && (y - 10.0 / 48.0).abs() < 1e-4), "{:?}", segs[0]);
    }
}

#[test]
fn numbers_are_read_as_svg_writes_them() {
    assert_eq!(numbers("1.5.5-2e1+3,4", 10), vec![1.5, 0.5, -20.0, 3.0, 4.0]);
    assert_eq!(numbers("M10-20", 10), vec![10.0, -20.0]);
}

#[test]
fn hostile_icons_never_panic() {
    let huge = format!("<svg viewBox='0 0 1 1'><path d='M0 0{}'/></svg>", " L1 1".repeat(200_000));
    for svg in [
        &b""[..],
        b"not xml",
        b"<svg/>",
        b"<svg viewBox='0 0 0 0'><rect width='1' height='1'/></svg>",
        b"<svg viewBox='nan nan 1 1'><rect width='1' height='1'/></svg>",
        b"<svg><path d='A 1e38 1e38 0 1 1 1e38 1e38 a0 0 0 0 0 1 1 Q'/></svg>",
        b"<svg><g transform='matrix(1e38 0 0 1e38 0 0) rotate(nan)'><circle r='1e38'/></g></svg>",
        b"<svg><linearGradient id='a' href='#a'/><rect width='1' height='1' fill='url(#a)'/></svg>",
        b"<svg><polygon points='1 2 3'/><rect width='-1' height='5'/></svg>",
        huge.as_bytes(),
    ] {
        let _ = icon_items(svg);
    }
    let deep = format!("<svg>{}<rect width='1' height='1'/></svg>", "<g>".repeat(10_000));
    let _ = icon_items(deep.as_bytes());
    assert!(icon_items(&vec![b' '; MAX_BYTES + 1]).is_err());
}
