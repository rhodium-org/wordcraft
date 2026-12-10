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
        egui::RichText::new(tl!(
            "Mermaid: a flowchart, sequence, state, class or architecture diagram, or a mindmap. The page shows it as you type."
        ))
        .color(t.text_dim),
    );
    ui.add_space(4.0);
    // Room under the source for the error line, and for the icon packs of an architecture diagram.
    let below = if matches!(mermaid::parse(&draft.text), Ok(mermaid::Diagram::Architecture(_))) { 190.0 } else { 60.0 };
    let height = (ui.available_height() - below).max(120.0);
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
                    "This kind of diagram is kept but not drawn: WordCraft draws flowcharts, sequence, state, class and architecture diagrams, and mindmaps."
                ))
                .color(t.text_dim),
            );
        }
        None => {}
    }
    if matches!(mermaid::parse(&draft.text), Ok(mermaid::Diagram::Architecture(_))) {
        ui.add_space(6.0);
        icon_packs(app, ui);
    }
    ui.data_mut(|d| d.insert_temp(id, draft));
}

/// The installed icon packs, to add to and take away from. A pack is a vendor's download,
/// installed by the person under the vendor's own terms: WordCraft ships none.
fn icon_packs(app: &mut WordApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    ui.label(egui::RichText::new(tl!("Icon packs")).strong());
    ui.label(
        egui::RichText::new(tl!("Name an icon with its pack in front, e.g. aws:lambda. A pack is a zip of SVG icons you download from its maker."))
            .color(t.text_dim),
    );
    let packs = wordcraft_engine::cmd::diagram::packs::list();
    for p in &packs {
        let name = p["name"].as_str().unwrap_or("").to_string();
        ui.horizontal(|ui| {
            ui.label(format!("{name} · {} {}", p["icons"], tl!("icons")));
            if ui.small_button(tl!("Remove")).clicked() {
                let _ = app.run("diagram.removeIconPack", json!({"name": name}));
            }
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let id = egui::Id::unique("diagram_icon_pack_name");
        let mut name: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut name).hint_text(tl!("Pack name, e.g. aws")).desired_width(110.0))
                .accessible_name(tl!("Pack name"));
            let ok = wordcraft_engine::cmd::diagram::packs::valid_name(&name);
            if ui.add_enabled(ok, egui::Button::new(tl!("Add icon pack…"))).clicked() {
                let req = crate::file_dialogs::FileDialogRequest::Open { purpose: "iconPack".into() };
                let _ = app.ask_file(req, crate::file_dialogs::AfterPick::IconPack { name: name.clone() });
            }
        });
        ui.data_mut(|d| d.insert_temp(id, name));
    }
}
