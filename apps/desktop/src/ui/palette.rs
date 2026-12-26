//! "Go to anything" (⌘P) and the keyboard shortcuts sheet (?).

use crate::keys::{self, Act, SHORTCUTS};
use crate::state::App;
use crate::theme::{Control, GLYPH, GLYPH_SMALL, g, icon, style};
use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, row, text};
use rune_kit::{Dialog, Kit, TextInput};

/// A key drawn as a keycap: "g a" is two caps.
pub fn kbd(keys: &str, k: &Kit) -> El {
    let c = &k.c;
    let mut r = row().gap(4.0).items_center();
    for (i, part) in keys::shown(keys).split(" or ").enumerate() {
        if i > 0 {
            r = r.child(text("or").font(k.ty.small).color(c.text_faint));
        }
        for cap in part.split(' ').filter(|p| !p.is_empty()) {
            r = r.child(text(cap.to_string()).font(style(k.ty.small, 11.0, 500.0)).color(c.text_muted).px(6.0).py(1.0).min_w(18.0).center().radius(k.radius.sm).fill(c.layer_02).border(1.0, c.border_weak));
        }
    }
    r
}

fn move_to(s: &mut App, at: usize, tx: &mut Tx) {
    s.palette_at = at;
    tx.scroll_into_view_in("palette-list", format!("pal-{at}"));
}

fn choose(s: &mut App, at: usize, tx: &mut Tx) {
    let items = keys::palette_items(s, &s.palette_query.text);
    if let Some(act) = items.action(at) {
        s.palette_open = false;
        keys::run(s, act, tx);
    }
}

fn result_row(s: &App, it: &keys::Item, i: usize, on: bool, k: &Kit) -> El {
    let c = &k.c;
    let paper = matches!(it.act, Act::Paper(_));
    let glyph = glyph(&it.act);
    let mut r = row()
        .w_full()
        .gap(10.0)
        .items_center()
        .px(10.0)
        .py(8.0)
        .radius(k.radius.md)
        .hover_fill(c.layer_01)
        .child(icon(glyph, GLYPH_SMALL, if on { c.text_accent } else { c.text_faint }, k))
        .child(text(it.title.clone()).font(if on { k.ty.ui_medium } else { k.ty.ui }).color(c.text_base).truncate().shrink());
    if paper || !s.palette_query.text.trim().is_empty() {
        r = r.child(text(it.detail.clone()).font(k.ty.small).color(c.text_faint).truncate().shrink());
    }
    r = r.child(crate::ui::list::el_spacer());
    if !it.keys.is_empty() {
        r = r.child(kbd(&it.keys, k).a11y_hidden()).description(format!("Shortcut: {}", keys::shown(&it.keys)));
    }
    if on {
        r = r.fill(crate::theme::selected(k));
    }
    let act = it.act.clone();
    r.role("option").label(format!("{} {}", it.title, it.detail)).a11y_selected(on)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            s.palette_open = false;
            keys::run(s, act.clone(), tx);
        }).key(format!("pal-{i}"))
}

pub fn palette(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !s.palette_open {
        return;
    }
    let c = &k.c;
    let items = keys::palette_items(s, &s.palette_query.text);
    let n = items.items.len() + items.papers.len();
    let at = s.palette_at.min(n.saturating_sub(1));
    let input = TextInput::new(&s.palette_query)
        .label("Go to a paper, page or command")
        .active_descendant((n > 0).then(|| format!("pal-{at}")))
        .placeholder("Go to a paper, a page or a command…")
        .on_edit(|s: &mut App| &mut s.palette_query)
        .on_change(|s: &mut App, _: &mut Tx| s.palette_at = 0)
        .on_key_preview(move |s: &mut App, ev: &KeyEvent, tx: &mut Tx| {
            let ctrl = |ch| ev.mods.ctrl && matches!(&ev.key, Key::Text(t) if t == ch);
            match &ev.key {
                Key::Down => move_to(s, (s.palette_at + 1) % n.max(1), tx),
                Key::Up => move_to(s, (s.palette_at + n.max(1) - 1) % n.max(1), tx),
                Key::Enter => {
                    let at = s.palette_at;
                    choose(s, at, tx);
                }
                Key::Escape => s.palette_open = false,
                _ if ctrl("n") => move_to(s, (s.palette_at + 1) % n.max(1), tx),
                _ if ctrl("p") => move_to(s, (s.palette_at + n.max(1) - 1) % n.max(1), tx),
                _ => return false,
            }
            true
        })
        .build(k)
        .key("palette-input");
    let mut list = col().w_full().gap(2.0);
    let mut last_group = "";
    let header = |group: &str, first| text(group.to_string()).font(k.ty.small_medium).color(c.text_faint).px(10.0).pt(if first { 2.0 } else { 10.0 }).pb(4.0);
    for (i, it) in items.items.iter().enumerate() {
        if s.palette_query.text.trim().is_empty() && it.detail != last_group {
            list = list.child(header(&it.detail, i == 0));
            last_group = &it.detail;
        }
        list = list.child(result_row(s, it, i, i == at, k));
    }
    if !items.papers.is_empty() {
        let start = items.items.len();
        let kit = k.clone();
        let papers = items.papers;
        let rows = col().key("palette-papers").w_full().gap(2.0).growth(rune::GrowthSpec::default())
            .virtual_rows(
                papers.len(),
                34.0,
                move |_: &App, i| format!("pal-{}", start + i).into(),
                move |s: &App, i| s.paper(papers[i]).map_or_else(rune::el, |p| {
                    result_row(s, &keys::paper_item(p), start + i, start + i == at, &kit)
                }),
            )
            .virtual_rows_version(start);
        list = list.child(header("Papers", false)).child(rows);
    }
    let footer = row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(row().gap(6.0).items_center().child(kbd("↑ ↓", k)).child(text("move").font(k.ty.small).color(c.text_faint)))
        .child(row().gap(6.0).items_center().child(kbd("Enter", k)).child(text("open").font(k.ty.small).color(c.text_faint)))
        .child(row().gap(6.0).items_center().child(kbd("Esc", k)).child(text("close").font(k.ty.small).color(c.text_faint)))
        .child(crate::ui::list::el_spacer())
        .child(row().gap(6.0).items_center().child(kbd("?", k)).child(text("all keys").font(k.ty.small).color(c.text_faint)));
    Dialog::new("palette", "Go to anything")
        .header(false)
        .width(640.0)
        .fit()
        .body_padded(false)
        .body_scrollable(false)
        .click_outside(true)
        .on_close(|s: &mut App| s.palette_open = false)
        .child(
            col()
                .w_full()
                .child(row().w_full().gap(10.0).items_center().px(12.0).py(10.0).border_sides([0.0, 0.0, 1.0, 0.0], c.border_weak).child(icon(g::SEARCH, GLYPH, c.text_faint, k)).child(input.grow(1.0)))
                .child(col().key("palette-list").role("listbox").label("Results").w_full().h(420.0).px(6.0).py(6.0).scroll(ScrollSpec::default()).child(list))
                .child(footer.px(12.0).py(8.0).border_sides([1.0, 0.0, 0.0, 0.0], c.border_weak)),
        )
        .open(true)
        .build(k, layer);
}

/// The sidebar's icon for a place, else one for the kind of command.
fn glyph(act: &Act) -> &'static str {
    use crate::state::{Filter, Page};
    match act {
        Act::Paper(_) => g::FILE_TEXT,
        Act::Ask(_) | Act::Page(Page::Ask) => g::COMMENTS,
        Act::Filter(Filter::All) => g::BOOK,
        Act::Filter(Filter::Starred) | Act::Star => g::STAR,
        Act::Filter(Filter::NeedsPdf) => g::PDF,
        Act::Filter(Filter::Unread) => g::SQUARE_O,
        Act::Filter(Filter::Attention) => g::WARN,
        Act::Filter(Filter::Reading(r)) => crate::theme::read_glyph(*r),
        Act::Filter(Filter::Tag(_)) | Act::Page(Page::Tags) | Act::Tag => g::TAG,
        Act::Filter(Filter::Collection(_)) | Act::Collection => g::FOLDER,
        Act::Page(Page::Feed) | Act::CheckFeeds => g::RSS,
        Act::Page(Page::Queue) => g::QUEUE,
        Act::Page(Page::Compare) | Act::Sidebar => g::COLUMNS,
        Act::Page(Page::Settings) => g::COG,
        Act::Page(Page::Library) => g::BOOK,
        Act::Tab(_) => g::FILE_TEXT,
        Act::ReadingMode => g::EXPAND,
        Act::NextReadState => g::BOOKMARK,
        Act::Note => g::PENCIL,
        Act::OpenPdf => g::EXTERNAL,
        Act::DarkPages => g::MOON,
        Act::FindInPdf => g::SEARCH,
        Act::PdfContents => g::BARS,
        Act::PdfBack => g::ARROW_LEFT,
        Act::PdfForward => g::ARROW_RIGHT,
        Act::CopyLink => g::LINK,
        Act::CopyBibtex => g::COPY,
        Act::More => g::ELLIPSIS,
        Act::ReadAgain => g::REFRESH,
        Act::ExportPaper => g::UPLOAD,
        Act::Add => g::PLUS,
        Act::Search => g::SEARCH,
        Act::FeedsSeen => g::CHECK,
        Act::Pause(true) => g::PAUSE,
        Act::Pause(false) => g::PLAY,
        Act::Help => g::BULB,
        Act::Undo => g::HISTORY,
        Act::Remove => g::TRASH,
    }
}

pub fn help(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !s.help_open {
        return;
    }
    let c = &k.c;
    // Three columns: what works anywhere (and on the other pages), where g goes, the paper.
    let mut cols: Vec<El> = (0..3).map(|_| col().gap(16.0).grow(1.0).flex_basis(0.0).min_w(0.0)).collect();
    for (i, (group, keys)) in SHORTCUTS.iter().enumerate() {
        let mut g = col().w_full().gap(6.0).child(text(group.to_string()).font(k.ty.small_medium).color(c.text_faint).pb(2.0));
        for (key, what) in keys.iter() {
            g = g.child(row().w_full().gap(10.0).items_center().child(text(what.to_string()).font(k.ty.small).color(c.text_base).wrap().shrink().grow(1.0)).child(kbd(key, k)));
        }
        let at = match i {
            1 => 1,
            2 => 2,
            _ => 0,
        };
        cols[at] = std::mem::replace(&mut cols[at], col()).child(g);
    }
    let mut grid = row().w_full().gap(24.0).items_start().px(24.0).pt(4.0).pb(24.0);
    for c in cols {
        grid = grid.child(c);
    }
    Dialog::new("help", "Keyboard shortcuts")
        .description("Everything has a key. ⌘P finds the rest, and shows the key beside each command.".replace('⌘', keys::CMD))
        .width(1080.0)
        .fit()
        .body_scrollable(true)
        .click_outside(true)
        .on_close(|s: &mut App| s.help_open = false)
        .on_key(|s: &mut App, ev: &KeyEvent, _: &mut Tx| {
            if matches!(&ev.key, Key::Text(t) if t == "?") {
                s.help_open = false;
                return true;
            }
            false
        })
        .child(grid)
        .open(true)
        .build(k, layer);
}

/// The status bar's hint: the waiting `g`, else where to start.
pub fn hint(s: &App, k: &Kit) -> El {
    let c = &k.c;
    if s.g_pending {
        let mut r = row().gap(8.0).items_center().child(text("Go to:").font(k.ty.small_medium).color(c.text_accent));
        for (key, what) in [("a", "all"), ("s", "starred"), ("n", "new"), ("q", "queue"), ("w", "attention"), ("t", "to read"), ("d", "read"), ("k", "ask"), (",", "settings")] {
            r = r.child(row().gap(4.0).items_center().child(kbd(key, k)).child(text(what).font(k.ty.small).color(c.text_muted)));
        }
        return r;
    }
    row()
        .gap(10.0)
        .items_center()
        .child(row().gap(4.0).items_center().min_h(24.0).role("button").keyboard(k)
            .child(kbd("⌘P", k)).child(text("go to").font(k.ty.small).color(c.text_faint))
            .help("Go to a paper, page or command").on_press(keys::open_palette).key("go-to-btn"))
        .child(row().gap(4.0).items_center().min_h(24.0).role("button").keyboard(k)
            .child(kbd("?", k)).child(text("keys").font(k.ty.small).color(c.text_faint))
            .help("All the keyboard shortcuts").on_press(|s: &mut App| s.help_open = true).key("keys-btn"))
}
