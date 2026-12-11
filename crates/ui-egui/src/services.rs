use super::state::DefaultApp;
use super::{FileDialogAnswer, FileDialogRequest, WordApp, async_saves, host_places, paste_picture, printing};

/// Platform services injected by the host (file dialogs, file I/O).
#[derive(Default)]
pub struct Services {
    /// Desktop: discover configured printers on a worker.
    pub printers: Option<printing::Discover>,
    /// Desktop: submit the PDF with the chosen settings on a worker.
    pub print_native: Option<printing::Submit>,
    /// Desktop: stop the print job still waiting to be sent (on a sleeping printer's driver,
    /// say). `true`: it will never be sent; `false`: it was already being sent.
    pub cancel_print: Option<Box<dyn Fn() -> bool>>,
    /// Pick a file to open; the argument says what for (`document`, `picture`).
    pub pick_open: Option<Box<dyn Fn(&str) -> Option<String>>>,
    /// Pick a path to save to, given a suggested name.
    pub pick_save: Option<Box<dyn Fn(&str) -> Option<String>>>,
    /// Desktop: show a native file dialog without blocking the UI thread (#94); used instead of
    /// `pick_open` / `pick_save` when set. The host sends the picked path (`Ok(None)` when
    /// cancelled) through the returned channel once the user answers, and wakes the UI; a dropped
    /// sender counts as cancelled. An `Err` says no system dialog could be shown, and the app shows
    /// its built-in file browser instead (#576). The app shows one dialog at a time ([`file_dialogs`]).
    pub file_dialog: Option<Box<dyn Fn(FileDialogRequest) -> std::sync::mpsc::Receiver<FileDialogAnswer>>>,
    /// Web: open a file picker; the file arrives later through `inbox`.
    pub open_async: Option<Box<dyn Fn(&str)>>,
    /// Web: files (name, bytes) delivered asynchronously (picker, drag and drop).
    pub inbox: Option<Inbox>,
    /// Web: pictures pasted from the browser's clipboard (the bytes; the name is ignored). Kept
    /// apart from `inbox` because a paste only lands in the document when the page is the edit
    /// target (#1349), where a dropped or opened file always lands.
    pub pasted: Option<Inbox>,
    /// Web: hand bytes to the browser as a download. An error means no download started (the
    /// browser can't tell the page whether the user then kept the file).
    pub download: Option<Box<dyn Fn(&str, &[u8]) -> Result<(), String>>>,
    /// Web: saves that `download` started and that finish later (the browser's save picker,
    /// #1315). The hook starts a ticket for such a save and reports how it ended; until then the
    /// document's save isn't confirmed, and a New/Open held back by the Save Changes prompt waits.
    pub async_saves: Option<async_saves::AsyncSaves>,
    /// Web, framed by a page that keeps the files (`?host=parent`): set alongside `download`,
    /// Save, Save As and Export hand the bytes to that page instead, with whether it was Save As
    /// ([`HostSaveFn`]: true for a `file.saveAs` in a format that keeps everything, which File ›
    /// Export to such a format runs too, and for a Save under a name the page never sent; false
    /// for Save and for copies: the PDF and PNG exports and Save As in a format that doesn't keep
    /// everything). Save then writes the opened file
    /// under its own name and format, as on the desktop, and a Save or Save As that keeps
    /// everything makes that name the document's file, so the next Save goes to it.
    pub host_save: Option<HostSaveFn>,
    /// Web, hosted: the places the host page keeps documents in ([`host_places`]). Backstage
    /// Open and Save As list them, File › Info and Recent show where a document from one lives.
    pub host_places: Option<host_places::HostPlaces>,
    /// Web, hosted: ask the host to open a document from one of its places (`wordcraft:open-request`):
    /// `(place, key)`, the key naming a document the host said lived there (a Recent entry), or
    /// none for the host to ask which. The document comes back as any host file does, through
    /// `inbox`. An error means the host wasn't asked.
    pub host_open: Option<Box<dyn Fn(&str, Option<&str>) -> Result<(), String>>>,
    /// Web, hosted: whether the host writes Save back in place (a file the browser keeps a handle
    /// to, a repository), so AutoSave can cover its documents. Without the hook, or while it says
    /// false, the web app's AutoSave stays off as before ([`crate::AutoSaveBlock::Browser`]).
    pub host_rewrites: Option<Box<dyn Fn() -> bool>>,
    /// Web host: hand Share to the hosting page, which knows who can see the document and how to
    /// invite them. `true` when it was handed over (the host said it shares, and the request went);
    /// Share then opens nothing here. `false`, or without the hook: Share offers Save As, as before.
    pub host_share: Option<Box<dyn Fn() -> bool>>,
    /// Web: told whether the document has unsaved changes after each pass, for the browser's
    /// leave-page guard (`beforeunload` runs between frames and can't ask the app).
    pub on_dirty: Option<Box<dyn Fn(bool)>>,
    /// Web, hosted: told which document the window shows after each pass ([`ShownDocument`]),
    /// so a host page that keeps documents for the app knows which one its controls are about.
    /// Called every frame; the host repeats nothing it already said.
    pub on_document: Option<Box<dyn Fn(&ShownDocument)>>,
    /// Web, hosted: told the user's name (`file.setAuthor`, File › Options) after each pass, so a
    /// host page that named the user hears when they change it in the app. Called every frame;
    /// the host repeats nothing it already said.
    pub on_author: Option<Box<dyn Fn(&str)>>,
    /// Web, hosted, several writing one document (mesh-spike): told where this person is after
    /// each pass, as `collab.pull` would say it (`{caret: {id, off} | null, anchor: {id, off} |
    /// null}`, [`wordcraft_engine::cmd::collab::own_caret`]), once the host has made its first
    /// pull. A host page that shows the others where this person is hears a move in the pass
    /// that made it, not at its next pull. Called every frame; the host repeats nothing it
    /// already said.
    pub on_caret: Option<Box<dyn Fn(&serde_json::Value)>>,
    /// Web: hand PDF bytes to the browser's print dialog (no download or intermediate file).
    /// Desktop uses `print_native` instead. An error means nothing was opened.
    pub print: Option<Box<dyn Fn(&[u8]) -> Result<(), String>>>,
    /// Desktop: the picture on the system clipboard, if any — egui's paste only carries text
    /// (#45). Read when Paste finds no text; see [`paste_picture`].
    pub clipboard_picture: Option<Box<dyn Fn() -> Option<paste_picture::ClipboardPicture>>>,
    /// Whether the system has animation effects on (Windows: Animation effects; macOS: Reduce
    /// motion; Linux and the BSDs: the desktop's setting; browsers: `prefers-reduced-motion`), or
    /// `None` when it doesn't say. What "Use system setting" follows ([`theme::Animations`]).
    /// Asked every frame, so a change in the system's settings shows at once: the host answers
    /// from memory and does any slow asking elsewhere. Without the hook, animation effects stay on.
    pub animations_enabled: Option<Box<dyn Fn() -> Option<bool>>>,
    /// Desktop: the text on the system clipboard, if any. Ctrl+V gets it from egui's paste event;
    /// the ribbon and context-menu Paste read it here (#584).
    pub clipboard_text: Option<Box<dyn Fn() -> Option<String>>>,
    /// Desktop: the HTML on the system clipboard — another program's formatted copy (a Word
    /// document, a web page) — if any. Paste keeps its formatting (#687); see [`system_clipboard`].
    pub clipboard_html: Option<Box<dyn Fn() -> Option<String>>>,
    /// Desktop: put a copy on the system clipboard as (text, html, rtf, mathml): its text, with
    /// its HTML (equations as MathML, #816) and RTF beside it where the platform takes them, so
    /// other programs keep the formatting (#1523); an empty one isn't offered. `mathml` is a copy
    /// of one equation alone (else empty), for the platform's MathML formats, which Word reads a
    /// pasted equation from (#1297). `true` when the text and HTML are there; otherwise the copy's
    /// text goes through egui as usual.
    pub set_clipboard_rich: Option<Box<dyn Fn(&str, &str, &str, &str) -> bool>>,
    /// Web: the formats the browser's last paste event carried beside its text, and whether
    /// WordCraft's own copy is still on the clipboard; see [`crate::system_clipboard::PageClipboard`].
    /// With it, a Paste that can't read the clipboard (the ribbon, a menu) pastes WordCraft's own
    /// copy only while it is current, and otherwise says to press Ctrl+V.
    pub page_clipboard: Option<crate::system_clipboard::SharedPageClipboard>,
    /// Web: start reading the system clipboard (`navigator.clipboard.read()`) for a Paste that has
    /// no paste event's text (the ribbon, a menu, a touch screen). The host answers through
    /// [`crate::system_clipboard::PageClipboard::read_done`] and wakes the app, which then runs the
    /// paste. Called in the pass of the click or key that asked, so the browser's user activation
    /// covers it.
    pub read_clipboard: Option<Box<dyn Fn()>>,
    /// Desktop: the RTF on the system clipboard, where the platform offers it (#687).
    pub clipboard_rtf: Option<Box<dyn Fn() -> Option<String>>>,
    /// Desktop: the names of the formats on the system clipboard (MIME types, Windows format
    /// names), where the platform lists them, so a paste that finds nothing it can use says what
    /// is there instead of "empty" (#833).
    pub clipboard_formats: Option<Box<dyn Fn() -> Vec<String>>>,
    /// Web: keep a font the user added (stored file name, original bytes) for the next visit
    /// (#582). Desktop fonts are stored by the font database itself, in the app's font folder.
    pub store_font: Option<Box<dyn Fn(&str, &[u8])>>,
    /// Web: forget a stored font (its stored file name) once the user removes it.
    pub forget_font: Option<Box<dyn Fn(&str)>>,
    /// Web: request browser to query and load local installed fonts (`window.queryLocalFonts()`).
    pub load_system_fonts: Option<Box<dyn Fn()>>,
    /// Desktop: File › Options › General › Make WordCraft the default for Word documents (#295),
    /// only from that button (never a programmatic command). Windows opens the Settings app's
    /// Default apps page (apps can't set defaults themselves); Linux and BSD set it with
    /// `xdg-mime`. `None` (web, macOS) hides the button; macOS shows how to do it in Finder
    /// instead. An error means nothing changed.
    pub make_default_app: Option<Box<dyn Fn() -> Result<DefaultApp, String>>>,
    /// Desktop: write the app's current preferences out now, not only at exit (#2716): a
    /// document taken off the recent list should survive the app being killed before a normal
    /// close. `Ok(true)`: written; `Ok(false)`: nothing written because the host keeps no
    /// preferences (switched off, no settings folder); an error is the reason the write failed.
    /// The recent commands report these as `saved` true / null / false. `None` (web, tests) keeps
    /// the change to this run and reports `saved: null`.
    pub save_prefs: Option<Box<dyn Fn(&WordApp) -> Result<bool, String>>>,
    /// Desktop: the app's own user templates folder (`Templates` in the settings folder, #2852),
    /// used while File › Options names none. File › New lists personal templates from it and Save
    /// as Word Template starts in it. `None` (web) hides personal templates.
    pub templates_dir: Option<std::path::PathBuf>,
}

/// Files delivered asynchronously.
pub type Inbox = std::sync::Arc<std::sync::Mutex<Vec<(String, Vec<u8>)>>>;

/// [`Services::host_save`]: `(file name, bytes, save_as)`. An error means the page didn't get
/// the file, and the save failed.
pub type HostSaveFn = Box<dyn Fn(&str, &[u8], bool) -> Result<(), String>>;

/// The document a window shows, for a host page ([`Services::on_document`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownDocument {
    /// The session's id for it ([`wordcraft_engine::Session::document_id`]): the same while it is open.
    pub id: u64,
    /// Its file's name, as the host sent it or a Save As named it; `None` for a document with no
    /// file yet (File › New, a template).
    pub name: Option<String>,
    /// What the title bar calls it (`Document1` for an untitled one).
    pub title: String,
    /// `false` for the Start screen's placeholder: no document is open.
    pub open: bool,
    /// Unsaved changes, or a save still waiting for its answer.
    pub dirty: bool,
    /// Every open document's id, this one included: one the host kept that is gone was closed.
    pub documents: Vec<u64>,
    /// The built-in template it was started from (`file.new`'s `template`: `sample`, `letter`,
    /// `resume`, `report`); `None` for a blank one, a file, or a personal template. A host that
    /// keeps one document to a tab starts the same template in the tab it opens for a new one.
    pub template: Option<String>,
}
