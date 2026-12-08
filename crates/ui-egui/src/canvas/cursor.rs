use super::navigation::{page_at, page_to_screen};
use super::pages::{page_render_options, page_screen_scale};
use super::story::dims_body;
use super::{Color32, DocLayout, Hash, Hasher, Pos, Pos2, WordApp};

/// Caret position on screen.
pub fn caret_screen(app: &mut WordApp) -> Option<(Pos2, f32)> {
    let focus = app.session.sel.focus.clone();
    position_screen(app, &focus)
}

/// Where a caret at `pos` would be drawn on screen, and how tall: none when it is not on a page
/// laid out on screen. Reads the layout only.
pub fn position_screen(app: &mut WordApp, pos: &Pos) -> Option<(Pos2, f32)> {
    let l = app.session.layout();
    let c = l.caret_on(pos, app.session.page_hint)?;
    let p = page_to_screen(app, c.page, c.x, c.top)?;
    let scale = app
        .canvas
        .page_rects
        .get(c.page)
        .and_then(|r| l.pages.get(c.page).map(|page| page_screen_scale(*r, page, app.canvas.scale)))
        .unwrap_or(app.canvas.scale);
    Some((p, c.height.max(c.width) * scale))
}

pub fn pos_from_screen(app: &mut WordApp, p: Pos2) -> Option<Pos> {
    let layout = app.session.layout();
    let (page, x, y) = page_at(&app.canvas.page_rects, &layout, app.canvas.scale, p)?;
    let story = app.session.sel.focus.story;
    app.session.layout().hit(page, x, y, story)
}

/// The caret colour that shows against `bg`: black or white, whichever contrasts more (WCAG
/// contrast ratio), as Word's caret inverts what lies under it (#299). A white caret on white
/// paper, or a black one on a dark page colour or highlight, would vanish.
pub(crate) fn caret_contrast(bg: wordcraft_doc::props::Rgb) -> Color32 {
    let lin = |v: u8| {
        let c = v as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let l = 0.2126 * lin(bg.0) + 0.7152 * lin(bg.1) + 0.0722 * lin(bg.2);
    // Contrast with black (l + 0.05) / 0.05 against with white 1.05 / (l + 0.05).
    if (l + 0.05) * (l + 0.05) >= 0.05 * 1.05 { Color32::BLACK } else { Color32::WHITE }
}

/// The input method's cursor in its composition, in chars: the end of the range it reports, or the
/// end of the composition when it reports none. The range comes from the OS: it is clamped to the text.
pub(super) fn preedit_cursor_chars(text: &str, range: Option<&std::ops::Range<usize>>) -> usize {
    let n = text.chars().count();
    range.map_or(n, |r| r.end.min(n))
}

/// The caret colour at page point (`x`, `y`) of page `page`: [`caret_contrast`] of the paper,
/// shading or highlight there. Cached until the layout, the view or the point changes, so the
/// blink doesn't rebuild the page's draw list every frame.
pub(super) fn caret_color_at(
    app: &mut WordApp,
    layout: &std::sync::Arc<DocLayout>,
    page: usize,
    x: f32,
    y: f32,
    view: u64,
    dim_body: bool,
) -> Color32 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (std::sync::Arc::as_ptr(layout) as usize, page, x.to_bits(), y.to_bits(), view).hash(&mut h);
    let key = h.finish();
    if let Some((k, c)) = app.canvas.caret_bg
        && k == key
    {
        return c;
    }
    let Some(p) = layout.pages.get(page) else { return Color32::BLACK };
    let bg = wordcraft_render::background_at(&app.session.doc, p, &page_render_options(app, dim_body), x, y);
    let c = caret_contrast(bg);
    app.canvas.caret_bg = Some((key, c));
    c
}

/// The caret colour at page point (`x`, `y`) of page `page`, uncached: for a caret drawn while
/// dragging, such as an inline picture's insertion cursor.
pub(crate) fn caret_color_on(app: &WordApp, layout: &DocLayout, page: usize, x: f32, y: f32) -> Color32 {
    let Some(p) = layout.pages.get(page) else { return Color32::BLACK };
    caret_contrast(wordcraft_render::background_at(&app.session.doc, p, &page_render_options(app, dims_body(app, layout)), x, y))
}

/// The other members' carets, when several write one document at once
/// (`collab.setOtherCarets`): a thin bar in each one's colour with their name above it. Each is
/// found again by its paragraph's id every frame, so it follows the others' changes, this
/// person's, scrolling, zoom and reflow; one not on a page on screen is not drawn. This person's
/// own caret is drawn after, over them.
/// How strongly another member's selection is shaded in their colour, out of 255: enough to
/// see whose it is, light enough to read the text through it.
const OTHERS_SELECTION_ALPHA: u8 = 56;

/// The other members' selections, each shaded in its member's colour from its anchor to its
/// caret, across paragraphs. Painted before this person's own selection, so that stays on top.
pub(super) fn paint_others_selections(
    app: &mut WordApp,
    painter: &egui::Painter,
    layout: &DocLayout,
    rects: &[egui::Rect],
    scale: f32,
    others: &[wordcraft_engine::cmd::collab::others::PlacedCaret],
) {
    app.canvas.others_shaded.clear();
    for c in others {
        let Some(anchor) = &c.anchor else { continue };
        if *anchor == c.pos {
            continue;
        }
        let fill = Color32::from_rgba_unmultiplied(c.colour.0, c.colour.1, c.colour.2, OTHERS_SELECTION_ALPHA);
        for (pi, r) in layout.selection_rects(&app.session.doc, anchor, &c.pos, app.session.page_hint) {
            let Some(pr) = rects.get(pi) else { continue };
            let s = layout.pages.get(pi).map_or(scale, |page| page_screen_scale(*pr, page, scale));
            let sr = egui::Rect::from_min_size(egui::pos2(pr.min.x + r.x * s, pr.min.y + r.y * s), egui::vec2(r.w * s, r.h * s));
            painter.rect_filled(sr, 0.0, fill);
            app.canvas.others_shaded.push((c.member.clone(), sr));
        }
    }
}

pub(super) fn paint_others(
    app: &mut WordApp,
    painter: &egui::Painter,
    layout: &DocLayout,
    rects: &[egui::Rect],
    scale: f32,
    others: Vec<wordcraft_engine::cmd::collab::others::PlacedCaret>,
) {
    app.canvas.others_drawn.clear();
    for c in others {
        let Some(at) = layout.caret_on(&c.pos, app.session.page_hint) else { continue };
        let Some(pr) = rects.get(at.page) else { continue };
        let s = layout.pages.get(at.page).map_or(scale, |page| page_screen_scale(*pr, page, scale));
        let x = (pr.min.x + at.x * s).round() + 0.5;
        let y0 = pr.min.y + at.top * s;
        let y1 = y0 + at.height.max(1.0) * s;
        let colour = Color32::from_rgb(c.colour.0, c.colour.1, c.colour.2);
        painter.line_segment([egui::pos2(x, y0), egui::pos2(x, y1)], egui::Stroke::new(2.0, colour));
        if !c.label.is_empty() {
            let g = painter.layout_no_wrap(c.label.clone(), crate::theme::regular(11.0), caret_contrast(c.colour));
            let size = g.size() + egui::vec2(8.0, 2.0);
            let tag = egui::Rect::from_min_size(egui::pos2(x - 1.0, y0 - size.y), size);
            painter.rect_filled(tag, egui::CornerRadius { nw: 3, ne: 3, se: 3, sw: 0 }, colour);
            painter.galley(tag.min + egui::vec2(4.0, 1.0), g, Color32::PLACEHOLDER);
        }
        app.canvas.others_drawn.push((c.member, egui::Rect::from_min_max(egui::pos2(x - 1.0, y0), egui::pos2(x + 1.0, y1))));
    }
}
