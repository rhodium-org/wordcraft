//! The ids one part of a document names another by, found wherever they are written.
//!
//! A list, a list definition, a part (a header, a footer, a note, a text box, a comment's text)
//! and a comment are each named by a number, and other parts of the document hold that number.
//! [`Ids::ids`] hands every such number to a function that may change it, in an order that is
//! the same for the same content. Shared editing uses it to change one person's numbers for
//! names that are unique everywhere, and back. A shape's drawing id, and the ids a connector's
//! ends are glued to, are numbers of this kind too ([`IdKind::Drawing`]).
//!
//! [`Ids::media`] does the same for the pictures a value shows: every [`crate::Document::media`]
//! key in it, which shared editing changes for a name made from the picture's bytes.
//!
//! Not visited: revision indexes, permission ranges, and the parts an object kept from its file
//! names (`Embedded::refs`, kept in `Document::passthrough`).

use std::sync::Arc;

use super::block::{Block, Blocks};
use super::graphic::GraphicItem;
use super::numbering::{AbstractNum, Num};
use super::para::{InlineObject, Paragraph};
use super::parts::{NoteSeparators, Part};
use super::props::ParaProps;
use super::review::{BuildingBlock, Comment};
use super::section::{HeaderSet, SectionProps};
use super::styles::{Style, StyleSheet};

/// What a number names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IdKind {
    /// A key of `Document::parts`.
    Part,
    /// A list: `Num::id`.
    Num,
    /// A list definition: `AbstractNum::id`.
    Abstract,
    /// A key of `Document::comments`.
    Comment,
    /// A shape's drawing id (`ShapeExtra::id`), which a connector's ends name (`ConnEnd::id`).
    Drawing,
}

/// Given each number with what it names.
pub type Visit<'a> = &'a mut dyn FnMut(IdKind, &mut u32);

/// Given each picture's `Document::media` key.
pub type VisitMedia<'a> = &'a mut dyn FnMut(&mut String);

/// The deepest a group of shapes is followed into.
const MAX_GROUP_DEPTH: usize = 8;

pub trait Ids {
    /// Every number in `self` that names a list, a list definition, a part, a comment or a
    /// drawing.
    fn ids(&mut self, f: Visit);

    /// Every picture key in `self`. Nothing, for what shows no pictures.
    fn media(&mut self, _f: VisitMedia) {}
}

fn numbering(p: &mut ParaProps, f: Visit) {
    // 0 is "no list", not a list's number.
    if let Some(n) = p.numbering.as_mut().filter(|n| n.num != 0) {
        f(IdKind::Num, &mut n.num);
    }
    if let Some(n) = p.fmt_change.as_mut().and_then(|c| c.old.numbering.as_mut()).filter(|n| n.num != 0) {
        f(IdKind::Num, &mut n.num);
    }
}

fn header_set(h: &mut HeaderSet, f: Visit) {
    let HeaderSet { default, first, even } = h;
    for id in [default, first, even].into_iter().flatten() {
        f(IdKind::Part, id);
    }
}

fn object(o: &mut InlineObject, depth: usize, f: Visit) {
    match o {
        InlineObject::Shape { story, extra, .. } => {
            if let Some(id) = story {
                f(IdKind::Part, id);
            }
            // 0 is "no drawing id", not one.
            if extra.id != 0 {
                f(IdKind::Drawing, &mut extra.id);
            }
            for end in [&mut extra.start, &mut extra.end].into_iter().flatten() {
                if end.id != 0 {
                    f(IdKind::Drawing, &mut end.id);
                }
            }
        }
        InlineObject::Group { children, .. } => {
            if depth < MAX_GROUP_DEPTH {
                for c in children {
                    object(&mut c.obj, depth + 1, f);
                }
            }
        }
        InlineObject::NoteRef { id, .. } => f(IdKind::Part, id),
        InlineObject::CommentStart { id } | InlineObject::CommentEnd { id } => f(IdKind::Comment, id),
        // Every other kind is named here so that a new one is a decision, not an oversight.
        InlineObject::Image { .. }
        | InlineObject::Graphic { .. }
        | InlineObject::Field { .. }
        | InlineObject::FieldStart { .. }
        | InlineObject::FieldEnd
        | InlineObject::ControlStart { .. }
        | InlineObject::ControlEnd
        | InlineObject::BookmarkStart { .. }
        | InlineObject::BookmarkEnd { .. }
        | InlineObject::PermStart { .. }
        | InlineObject::PermEnd { .. }
        | InlineObject::Equation { .. }
        | InlineObject::Ruby { .. }
        | InlineObject::PositionalTab { .. }
        | InlineObject::Opaque { .. } => {}
    }
}

fn object_media(o: &mut InlineObject, depth: usize, f: VisitMedia) {
    match o {
        InlineObject::Image { media, .. } => f(media),
        InlineObject::Graphic { graphic, .. } => {
            // Copied only when it shows a picture: most charts and diagrams share theirs.
            if graphic.items.iter().any(|i| matches!(i, GraphicItem::Image { .. })) {
                for i in &mut Arc::make_mut(graphic).items {
                    if let GraphicItem::Image { media, .. } = i {
                        f(media);
                    }
                }
            }
        }
        InlineObject::Group { children, .. } => {
            if depth < MAX_GROUP_DEPTH {
                for c in children {
                    object_media(&mut c.obj, depth + 1, f);
                }
            }
        }
        // Every other kind is named here so that a new one is a decision, not an oversight.
        InlineObject::Shape { .. }
        | InlineObject::NoteRef { .. }
        | InlineObject::CommentStart { .. }
        | InlineObject::CommentEnd { .. }
        | InlineObject::Field { .. }
        | InlineObject::FieldStart { .. }
        | InlineObject::FieldEnd
        | InlineObject::ControlStart { .. }
        | InlineObject::ControlEnd
        | InlineObject::BookmarkStart { .. }
        | InlineObject::BookmarkEnd { .. }
        | InlineObject::PermStart { .. }
        | InlineObject::PermEnd { .. }
        | InlineObject::Equation { .. }
        | InlineObject::Ruby { .. }
        | InlineObject::PositionalTab { .. }
        | InlineObject::Opaque { .. } => {}
    }
}

impl Ids for Paragraph {
    fn media(&mut self, f: VisitMedia) {
        for o in &mut self.objects {
            object_media(o, 0, f);
        }
    }

    fn ids(&mut self, f: Visit) {
        numbering(&mut self.props, f);
        for o in &mut self.objects {
            object(o, 0, f);
        }
        if let Some(s) = self.section.as_deref_mut() {
            s.ids(f);
        }
    }
}

impl Ids for SectionProps {
    fn ids(&mut self, f: Visit) {
        header_set(&mut self.headers, f);
        header_set(&mut self.footers, f);
        if let Some(c) = self.fmt_change.as_mut() {
            header_set(&mut c.old.headers, f);
            header_set(&mut c.old.footers, f);
        }
    }
}

impl Ids for Block {
    fn media(&mut self, f: VisitMedia) {
        let mut todo = vec![self];
        while let Some(b) = todo.pop() {
            match b {
                Block::Para(p) => p.media(f),
                Block::Table(t) => {
                    let mut inner: Vec<&mut Block> = Vec::new();
                    for row in t.rows.iter_mut() {
                        for cell in row.cells.iter_mut() {
                            if let Some(pic) = cell.props.picture.as_deref_mut() {
                                f(&mut pic.media);
                            }
                            inner.extend(cell.blocks.iter_mut().map(Arc::make_mut));
                        }
                    }
                    inner.reverse();
                    todo.extend(inner);
                }
            }
        }
    }

    fn ids(&mut self, f: Visit) {
        // Its own stack: tables however deeply nested, in document order.
        let mut todo = vec![self];
        while let Some(b) = todo.pop() {
            match b {
                Block::Para(p) => p.ids(f),
                Block::Table(t) => {
                    let mut inner: Vec<&mut Block> = Vec::new();
                    for row in t.rows.iter_mut() {
                        for cell in row.cells.iter_mut() {
                            inner.extend(cell.blocks.iter_mut().map(Arc::make_mut));
                        }
                    }
                    inner.reverse();
                    todo.extend(inner);
                }
            }
        }
    }
}

impl Ids for Blocks {
    fn ids(&mut self, f: Visit) {
        for b in self.iter_mut() {
            Arc::make_mut(b).ids(f);
        }
    }

    fn media(&mut self, f: VisitMedia) {
        for b in self.iter_mut() {
            Arc::make_mut(b).media(f);
        }
    }
}

impl Ids for Part {
    fn media(&mut self, f: VisitMedia) {
        self.blocks.media(f);
    }

    fn ids(&mut self, f: Visit) {
        self.blocks.ids(f);
        if let Some(next) = self.body.next.as_mut() {
            f(IdKind::Part, next);
        }
    }
}

impl Ids for Comment {
    fn ids(&mut self, f: Visit) {
        if let Some(parent) = self.parent.as_mut() {
            f(IdKind::Comment, parent);
        }
        f(IdKind::Part, &mut self.part);
    }
}

impl Ids for Style {
    fn ids(&mut self, f: Visit) {
        numbering(&mut self.para, f);
    }
}

/// The sheet's own settings only: each style is visited as itself.
impl Ids for StyleSheet {
    fn ids(&mut self, f: Visit) {
        numbering(&mut self.default_para, f);
    }
}

impl Ids for AbstractNum {
    fn ids(&mut self, f: Visit) {
        f(IdKind::Abstract, &mut self.id);
    }
}

impl Ids for Num {
    fn ids(&mut self, f: Visit) {
        f(IdKind::Num, &mut self.id);
        f(IdKind::Abstract, &mut self.abstract_id);
    }
}

impl Ids for NoteSeparators {
    fn ids(&mut self, f: Visit) {
        let NoteSeparators { separator, continuation_separator, continuation_notice } = self;
        for blocks in [separator, continuation_separator, continuation_notice].into_iter().flatten() {
            blocks.ids(f);
        }
    }

    fn media(&mut self, f: VisitMedia) {
        let NoteSeparators { separator, continuation_separator, continuation_notice } = self;
        for blocks in [separator, continuation_separator, continuation_notice].into_iter().flatten() {
            blocks.media(f);
        }
    }
}

impl Ids for Vec<BuildingBlock> {
    fn ids(&mut self, f: Visit) {
        for b in self.iter_mut() {
            b.blocks.ids(f);
        }
    }

    fn media(&mut self, f: VisitMedia) {
        for b in self.iter_mut() {
            b.blocks.media(f);
        }
    }
}

/// The page's background picture.
impl Ids for crate::Settings {
    fn ids(&mut self, _f: Visit) {}

    fn media(&mut self, f: VisitMedia) {
        if let Some(p) = self.page_picture.as_mut() {
            f(&mut p.media);
        }
    }
}
