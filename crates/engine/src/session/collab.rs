//! SPIKE (mesh-spike): what `cmd::collab` needs from the session's private state.

use super::{Arc, Document, Selection, Session};

impl Session {
    /// Runs `f` over the document and selection of every undo and redo step, so a change made by
    /// another person can be put into them too: Undo then takes back only this person's edits.
    pub(crate) fn collab_each_step(&mut self, mut f: impl FnMut(&mut Document, &mut Selection)) {
        for step in self.history.iter_mut().chain(self.redo.iter_mut()) {
            let step = Arc::make_mut(step);
            f(&mut step.doc, &mut step.sel);
        }
    }

    /// The body the next Undo (or Redo) would put back.
    pub(crate) fn collab_step_body(&self, redo: bool) -> Option<wordcraft_doc::Blocks> {
        let step = if redo { self.redo.last() } else { self.history.last() };
        step.map(|u| u.doc.body.clone())
    }

    /// After another person's change went in: the selection is made valid, what was only true of
    /// the old block indexes is dropped, and the layout is made again. No undo step is taken.
    pub(crate) fn collab_after_remote(&mut self, moved: bool, typed_in: bool) {
        if typed_in {
            self.typing_open = false;
        }
        if moved {
            self.typing = None;
            self.column = None;
            self.widened = None;
            self.also_selected.clear();
        }
        self.clamp_selection();
        self.touch();
    }
}
