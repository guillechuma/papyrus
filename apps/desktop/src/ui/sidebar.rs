//! The navigation sidebar: places, your reading pile, collections, Settings. Tags and the other
//! filters are in the list's own filter menu.

use crate::state::{App, Filter, Page};
use crate::theme::{GLYPH, g, gbtn, icon, read_glyph};
use crate::worker::Cmd;
use papyrus_core::ReadState;
use rune::{El, TextEdit, Tx};
use rune_kit::shell::{RowStatus, Sidebar, SidebarRow, SidebarSection};
use rune_kit::{Kit, TextInput};

/// A row's height: a finger needs more than a pointer.
fn row_height(k: &Kit) -> f32 {
    if k.touch_controls() { 44.0 } else { 30.0 }
}

fn nav(label: &str, glyph: &str, count: Option<usize>, selected: bool, k: &Kit) -> SidebarRow {
    let mut r = SidebarRow::new(label).avatar(icon(glyph, GLYPH, if selected { k.c.text_accent } else { k.c.icon_muted }, k)).height(row_height(k)).selected(selected);
    if let Some(n) = count {
        r = r.detail(n.to_string());
    }
    r
}

/// A row that filters the library.
fn filter_row(s: &App, label: &str, glyph: &str, f: Filter, n: usize, key: &str, k: &Kit) -> El {
    let on = s.page == Page::Library && s.filter == f;
    nav(label, glyph, Some(n), on, k).on_select(move |s: &mut App, _| s.set_filter(f.clone())).build(k).key(key.to_owned())
}

pub fn sidebar(s: &App, k: &Kit) -> El {
    let lib = s.page == Page::Library;
    let papers = &s.snap.papers;
    let count = |f: &dyn Fn(&papyrus_core::Paper) -> bool| papers.iter().filter(|p| f(p)).count();
    let waiting = count(&crate::state::needs_attention);
    let attention = lib && matches!(s.filter, Filter::Attention | Filter::NeedsPdf | Filter::Unread);
    // The library's row also stands for the filters and pages reached from it.
    let library = matches!(s.page, Page::Compare | Page::Tags) || lib && matches!(s.filter, Filter::All | Filter::Tag(_) | Filter::Reading(ReadState::Read | ReadState::None));

    let mut sb = Sidebar::new()
        .label("Library")
        .inset(0.0)
        .header_gap(2.0)
        .header_padding(0.0, 12.0)
        .row_gap(2.0)
        .header(nav("Library", g::BOOK, Some(papers.len()), library, k).on_select(|s: &mut App, _| s.set_filter(Filter::All)).build(k).key("nav-all"))
        .header(
            nav("Ask", g::COMMENTS, None, s.page == Page::Ask, k)
                .on_select(|s: &mut App, tx: &mut Tx| {
                    s.go(Page::Ask);
                    tx.focus("ask-input", false);
                })
                .build(k)
                .key("nav-ask"),
        )
        .header({
            let unseen = s.unseen_feed_items();
            nav("Following", g::RSS, (unseen > 0).then_some(unseen), s.page == Page::Feed, k).on_select(|s: &mut App, _| s.go(Page::Feed)).build(k).key("nav-feed")
        });
    // Papers that need you show up only while there are some.
    if waiting > 0 || attention {
        sb = sb.header(nav("Needs attention", g::WARN, Some(waiting), attention, k).on_select(|s: &mut App, _| s.set_filter(Filter::Attention)).build(k).key("nav-attention"));
    }
    // The status bar leads to the queue; a phone has none.
    let q = s.queue();
    let queued = q.waiting.len() + usize::from(q.running.is_some());
    if s.page == Page::Queue || s.compact.get() && queued > 0 {
        sb = sb.header(nav("Reading queue", g::QUEUE, Some(queued), s.page == Page::Queue, k).on_select(|s: &mut App, _| s.go(Page::Queue)).build(k).key("nav-progress"));
    }

    // Your reading pile.
    let pile = |r: ReadState, key| filter_row(s, r.label(), read_glyph(r), Filter::Reading(r), count(&|p| p.read_state == r), key, k);
    sb = sb
        .header(rune::el().h(14.0))
        .header(pile(ReadState::ToRead, "nav-to-read"))
        .header(pile(ReadState::Reading, "nav-reading"))
        .header(filter_row(s, "Starred", g::STAR, Filter::Starred, count(&|p| p.starred), "nav-starred", k));

    // Collections.
    let add_collection = gbtn(g::PLUS, "New collection", k)
        .on_press(|s: &mut App, tx: &mut Tx| {
            s.collection_adding = true;
            s.collection_edit = TextEdit::new("");
            tx.focus("new-collection", false);
        })
        .key("new-collection-btn");
    let mut rows: Vec<El> = s
        .snap
        .collections
        .iter()
        .map(|c| {
            let id = c.id;
            let sel = lib && s.filter == Filter::Collection(id);
            nav(&c.name, if sel { g::FOLDER_OPEN } else { g::FOLDER }, None, sel, k)
                // Where the × appears on hover, so it lines up with the other counts.
                .status(RowStatus::Other(rune::row().w_full().justify_end().child(rune::text(c.count.to_string()).font(k.ty.small).color(k.c.text_faint))))
                .on_select(move |s: &mut App, _| s.set_filter(Filter::Collection(id)))
                .on_close(move |s: &mut App, _| {
                    let name = s.snap.collections.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_default();
                    s.remove(crate::undo::Undoable::Collection(id), format!("Deleted the collection “{name}” (its papers stay)"));
                    if s.filter == Filter::Collection(id) {
                        s.set_filter(Filter::All);
                    }
                })
                .build(k)
                .key(format!("col-{id}"))
        })
        .collect();
    if s.collection_adding {
        rows.push(
            TextInput::new(&s.collection_edit).label("New collection name")
                .placeholder("Collection name")
                .on_edit(|s: &mut App| &mut s.collection_edit)
                .on_submit(|s: &mut App, _: &mut Tx| {
                    let name = s.collection_edit.text.trim().to_string();
                    if !name.is_empty() {
                        s.send(Cmd::NewCollection(name, None));
                    }
                    s.collection_adding = false;
                })
                .on_blur(|s: &mut App, _: &mut Tx| s.collection_adding = false)
                .build(k)
                .key("new-collection")
                .px(4.0),
        );
    } else if s.snap.collections.is_empty() {
        rows.push(rune::text("Group papers by project").font(k.ty.small).color(k.c.text_faint).px(10.0).py(4.0));
    }
    sb = sb.section(SidebarSection::new("Collections").action(add_collection).rows(rows));

    sb.footer(
        nav("Settings", g::COG, None, s.page == Page::Settings, k)
            .on_select(|s: &mut App, _| s.go(Page::Settings))
            .build(k)
            .key("nav-settings"),
    )
    .build(k)
}
