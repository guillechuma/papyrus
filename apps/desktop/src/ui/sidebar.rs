//! The navigation sidebar: library views, collections, tags, Ask, Settings.

use crate::state::{App, Filter, Page};
use crate::theme::{g, gbtn, icon, read_glyph};
use crate::worker::Cmd;
use papyrus_core::{ReadState, Status};
use rune::{El, TextEdit, Tx};
use rune_kit::shell::{Sidebar, SidebarRow, SidebarSection};
use rune_kit::{Kit, TextInput};

/// A row's height: a finger needs more than a pointer.
fn row_height(k: &Kit) -> f32 {
    if k.touch_controls() { 44.0 } else { 30.0 }
}
/// The most used tags; the rest are one click away on the Tags page.
const TAGS_SHOWN: usize = 8;

fn nav(label: &str, glyph: &str, count: Option<usize>, selected: bool, k: &Kit) -> SidebarRow {
    let mut r = SidebarRow::new(label).avatar(icon(glyph, 12.0, if selected { k.c.text_accent } else { k.c.icon_muted }, k)).height(row_height(k)).selected(selected);
    if let Some(n) = count {
        r = r.detail(n.to_string());
    }
    r
}

fn reading_row(s: &App, r: ReadState, k: &Kit) -> El {
    let sel = s.page == Page::Library && s.filter == Filter::Reading(r);
    let n = s.snap.papers.iter().filter(|p| p.read_state == r).count();
    nav(r.label(), read_glyph(r), Some(n), sel, k).on_select(move |s: &mut App, _| s.set_filter(Filter::Reading(r))).build(k).key(format!("nav-{}", r.as_str()))
}

pub fn sidebar(s: &App, k: &Kit) -> El {
    let lib = s.page == Page::Library;
    let papers = &s.snap.papers;
    let count = |f: &dyn Fn(&papyrus_core::Paper) -> bool| papers.iter().filter(|p| f(p)).count();
    let q = s.queue();
    let failed = count(&|p| p.status == Status::Failed);
    let busy = (q.waiting.len() + usize::from(q.running.is_some())).max(count(&|p| p.status.busy())) + failed;
    let needs = count(&|p| p.status == Status::NeedsPdf);
    let unread = count(&|p| p.status == Status::Unread);
    let starred = count(&|p| p.starred);

    let mut sb = Sidebar::new()
        .label("Library")
        .inset(0.0)
        .header_gap(2.0)
        .header_padding(0.0, 12.0)
        .row_gap(2.0)
        .header(nav("All papers", g::BOOK, Some(papers.len()), lib && s.filter == Filter::All, k).on_select(|s: &mut App, _| s.set_filter(Filter::All)).build(k).key("nav-all"))
        .header(nav("Starred", g::STAR, Some(starred), lib && s.filter == Filter::Starred, k).on_select(|s: &mut App, _| s.set_filter(Filter::Starred)).build(k).key("nav-starred"))
        .header(
            nav("Ask the library", g::COMMENTS, None, s.page == Page::Ask, k)
                .detail(if k.touch_controls() { String::new() } else { crate::keys::shown("⌘K") })
                .on_select(|s: &mut App, tx: &mut Tx| {
                    s.go(Page::Ask);
                    tx.focus("ask-input", false);
                })
                .build(k)
                .key("nav-ask"),
        )
        .header({
            let unseen = s.unseen_feed_items();
            let mut r = nav("New papers", g::RSS, None, s.page == Page::Feed, k);
            if unseen > 0 {
                r = r.detail(unseen.to_string());
            }
            r.on_select(|s: &mut App, _| s.go(Page::Feed)).build(k).key("nav-feed")
        });

    // Papers that need you show up only while there are some.
    if busy > 0 || s.page == Page::Queue {
        sb = sb.header(
            nav("Reading queue", g::QUEUE, Some(busy), s.page == Page::Queue, k)
                .on_select(|s: &mut App, _| s.go(Page::Queue))
                .build(k)
                .key("nav-progress"),
        );
    }
    if needs > 0 || s.filter == Filter::NeedsPdf {
        sb = sb.header(nav("Needs PDF", g::PDF, Some(needs), lib && s.filter == Filter::NeedsPdf, k).on_select(|s: &mut App, _| s.set_filter(Filter::NeedsPdf)).build(k).key("nav-needs"));
    }
    if unread > 0 || s.filter == Filter::Unread {
        sb = sb.header(nav("Not read yet", g::SQUARE_O, Some(unread), lib && s.filter == Filter::Unread, k).on_select(|s: &mut App, _| s.set_filter(Filter::Unread)).build(k).key("nav-unread"));
    }

    // Your reading pile.
    sb = sb.section(SidebarSection::new("Shelf").rows(vec![reading_row(s, ReadState::ToRead, k), reading_row(s, ReadState::Reading, k), reading_row(s, ReadState::Read, k)]));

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
            nav(&c.name, if sel { g::FOLDER_OPEN } else { g::FOLDER }, Some(c.count), sel, k)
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
            TextInput::new(&s.collection_edit)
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

    // Tags: the most used, all reachable from the tag manager.
    let mut tag_rows: Vec<El> = s
        .snap
        .tags
        .iter()
        .take(TAGS_SHOWN)
        .map(|t| {
            let tag = t.tag.clone();
            let sel = lib && s.filter == Filter::Tag(t.tag.clone());
            nav(&t.tag, g::TAG, Some(t.count), sel, k)
                .on_select(move |s: &mut App, _| s.set_filter(Filter::Tag(tag.clone())))
                .build(k)
                .key(format!("tag-{}", t.tag))
        })
        .collect();
    if s.snap.tags.len() > TAGS_SHOWN {
        tag_rows.push(
            SidebarRow::new(format!("All {} tags", s.snap.tags.len()))
                .avatar(icon(g::ELLIPSIS, 12.0, k.c.icon_faint, k))
                .height(row_height(k))
                .selected(s.page == Page::Tags)
                .on_select(|s: &mut App, _| s.go(Page::Tags))
                .build(k)
                .key("all-tags"),
        );
    }
    if s.snap.tags.is_empty() {
        tag_rows.push(rune::text("Tags appear as papers are read").font(k.ty.small).color(k.c.text_faint).px(10.0).py(4.0));
    }
    let manage = gbtn(g::PENCIL, "Manage tags", k).on_press(|s: &mut App| s.go(Page::Tags)).key("manage-tags");
    sb = sb.section(SidebarSection::new("Tags").action(manage).rows(tag_rows));

    sb.footer(
        nav("Settings", g::COG, None, s.page == Page::Settings, k)
            .on_select(|s: &mut App, _| s.go(Page::Settings))
            .build(k)
            .key("nav-settings"),
    )
    .build(k)
}
