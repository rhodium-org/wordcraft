//! The Diagram Source pane: the selected diagram's Mermaid source, edited as text.
//!
//! Each change that reads as a diagram goes into the document at once through
//! `diagram.setSource`, so the diagram on the page is the preview; typing in a row is one undo
//! step, as typing in the document is. A change that can't be read stays in the pane, with the
//! line it fails on, and the diagram keeps its last good source.

use egui::Ui;
use serde_json::json;
use wordcraft_doc::mermaid;

use crate::WordApp;
use crate::theme::Tokens;

/// What the pane holds between frames: the diagram it shows (by its source's address), the text
/// being edited, and whether the last change was typed here (to join it to the typing step).
#[derive(Clone, Default)]
struct Draft {
    shown: usize,
    text: String,
    typing: bool,
}

pub fn source_pane(app: &mut WordApp, ui: &mut Ui) {
    let Some(spec) = wordcraft_engine::cmd::diagram::selected_diagram(&app.session) else { return };
    let t = Tokens::get(ui.ctx());
    let id = egui::Id::unique("diagram_source_draft");
    let mut draft: Draft = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    let here = std::sync::Arc::as_ptr(&spec) as usize;
    if draft.shown != here {
        // Another diagram, or this one changed from elsewhere (Undo, someone else's edit).
        draft = Draft { shown: here, text: spec.source.clone(), typing: false };
    }
    ui.label(
        egui::RichText::new(tl!("Mermaid: a flowchart, sequence, state or class diagram, or a mindmap. The page shows it as you type."))
            .color(t.text_dim),
    );
    ui.add_space(4.0);
    let height = (ui.available_height() - 60.0).max(120.0);
    let r = egui::ScrollArea::vertical()
        .id_salt("diagram_source_scroll")
        .max_height(height)
        .show(ui, |ui| {
            ui.add_sized(
                [ui.available_width(), height],
                egui::TextEdit::multiline(&mut draft.text).id_salt("diagram_source").code_editor().desired_rows(12).lock_focus(true),
            )
            .accessible_name(tl!("Diagram source"))
        })
        .inner;
    let error = mermaid::parse(&draft.text).err();
    if r.changed() && error.is_none() {
        if draft.typing {
            app.session.join_next_undo();
        }
        if app.run("diagram.setSource", json!({"source": draft.text})).is_ok() {
            draft.typing = true;
            if let Some(now) = wordcraft_engine::cmd::diagram::selected_diagram(&app.session) {
                draft.shown = std::sync::Arc::as_ptr(&now) as usize;
            }
        }
    }
    if r.lost_focus() {
        draft.typing = false;
    }
    ui.add_space(4.0);
    match &error {
        Some(e) => {
            ui.label(egui::RichText::new(format!("{} {}: {}", tl!("Line"), e.line, e.message)).color(t.red));
        }
        None if matches!(mermaid::parse(&draft.text), Ok(mermaid::Diagram::Unsupported(_))) => {
            ui.label(
                egui::RichText::new(tl!(
                    "This kind of diagram is kept but not drawn: WordCraft draws flowcharts, sequence, state and class diagrams, and mindmaps."
                ))
                .color(t.text_dim),
            );
        }
        None => {}
    }
    ui.data_mut(|d| d.insert_temp(id, draft));
}
