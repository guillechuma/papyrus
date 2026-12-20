//! The middle column: add a paper, search, and the list of papers.

use crate::state::{App, Sort};
use crate::theme::{chip, g, icon, status_look, style};
use papyrus_core::{Paper, Status};
use rune::{El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, SegmentedControl, TextInput};

pub const WIDTH: f32 = 390.0;

fn add_bar(s: &App, k: &Kit) -> El {
    let input = TextInput::new(&s.add)
        .placeholder("Paste a DOI, arXiv id, link or PDF path…")
        .on_edit(|s: &mut App| &mut s.add)
        .on_submit(|s: &mut App, _: &mut Tx| s.submit_add())
        .build(k)
        .key("add-input")
        .grow(1.0)
        .shrink();
    let add = Button::new("Add").variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).on_press(|s: &mut App| s.submit_add()).build(k).key("add-btn");
    let open = Button::new(g::PDF)
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Regular)
        .help("Add PDF files…")
        .on_press(|_: &mut App, tx: &mut Tx| {
            let opts = FileDialogOptions { title: "Add PDFs".into(), ..FileDialogOptions::default() }.filter("PDF", &["pdf"]);
            tx.open_files(opts, |s: &mut App, r, _: &mut Tx| match r {
                Ok(Some(paths)) => s.add_files(&paths),
                Ok(None) => {}
                Err(e) => s.notify(format!("File dialog unavailable: {e}"), true),
            });
        })
        .build(k)
        .key("open-pdf-btn");
    row().w_full().gap(6.0).items_center().child(input).child(add).child(open)
}

fn search_bar(s: &App, k: &Kit) -> El {
    TextInput::new(&s.search)
        .placeholder(format!("{}  Search titles, findings, methods, tags…", g::SEARCH))
        .on_edit(|s: &mut App| &mut s.search)
        .on_change(|s: &mut App, _: &mut Tx| s.search_changed())
        .on_submit(|s: &mut App, _: &mut Tx| s.search_changed())
        .build(k)
        .key("search-input")
        .w_full()
}

fn paper_row(s: &App, p: &Paper, k: &Kit) -> El {
    let selected = s.selected == Some(p.id);
    let c = &k.c;
    let id = p.id;
    let mut meta = Vec::new();
    let authors = p.author_line();
    if !authors.is_empty() {
        meta.push(authors);
    }
    if let Some(y) = p.year {
        meta.push(y.to_string());
    }
    if let Some(v) = &p.venue {
        meta.push(v.clone());
    }
    let title = text(p.display_title().to_owned()).font(style(k.ty.ui_medium, 13.0, 600.0)).color(c.text_base).wrap().max_lines(2);
    let mut top = row().w_full().gap(6.0).child(col().grow(1.0).shrink().child(title));
    if p.starred {
        top = top.child(text(g::STAR).font(style(k.ty.ui, 11.0, 400.0)).color(c.text_accent));
    }
    let mut foot = row().w_full().gap(4.0).items_center().mt(2.0).clip_soft(0.0);
    if p.status != Status::Ready {
        let (color, glyph) = status_look(p.status, k);
        let label = s.progress.get(&p.id).filter(|_| p.status.busy()).cloned().unwrap_or_else(|| p.status.label().to_string());
        foot = foot.child(icon(glyph, 10.0, color, k)).child(text(label).font(k.ty.small).color(color).truncate().shrink());
    } else {
        for t in p.tags.iter().take(2) {
            foot = foot.child(chip(t, c.text_muted, if selected { c.layer_03 } else { c.layer_02 }, k).h(18.0).px(6.0));
        }
        if p.tags.len() > 2 {
            foot = foot.child(text(format!("+{}", p.tags.len() - 2)).font(k.ty.small).color(c.text_faint));
        }
    }
    col()
        .key(format!("paper-{}", p.id))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(3.0)
        .radius(k.radius.md)
        .fill(if selected { c.layer_02 } else { rune::Color::TRANSPARENT })
        .hover_fill(if selected { c.layer_02 } else { c.layer_01 })
        .border(1.0, if selected { c.border_base } else { rune::Color::TRANSPARENT })
        .role("listitem")
        .label(p.display_title().to_owned())
        .focusable(true)
        .on_press(move |s: &mut App| {
            s.save_notes();
            s.select(id);
        })
        .child(top)
        .child(text(meta.join(" · ")).font(k.ty.small).color(c.text_muted).truncate())
        .child(foot)
}

fn empty(s: &App, k: &Kit) -> El {
    let (title, hint) = if s.snap.papers.is_empty() {
        ("Your library is empty", "Paste a DOI above, or drop PDFs anywhere in the window.")
    } else if s.hits.is_some() {
        ("No matches", "Try other words: search covers titles, authors, summaries, methods and tags.")
    } else {
        ("Nothing here yet", "Papers you file here will show up in this list.")
    };
    col()
        .w_full()
        .py(48.0)
        .px(24.0)
        .gap(8.0)
        .items_center()
        .child(text(g::SCROLL).font(style(k.ty.ui, 28.0, 400.0)).color(k.c.text_faint))
        .child(text(title).font(k.ty.ui_medium).color(k.c.text_muted))
        .child(text(hint).font(k.ty.small).color(k.c.text_faint).wrap().align(rune::Align::Center))
}

pub fn list(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let papers = s.visible();
    let sort = SegmentedControl::new(&["Added", "Year", "Title"], Some(match s.sort {
        Sort::Added => 0,
        Sort::Year => 1,
        Sort::Title => 2,
    }))
    .fit()
    .on_pick(|s: &mut App, i, _: &mut Tx| s.sort = [Sort::Added, Sort::Year, Sort::Title][i.min(2)])
    .build(k)
    .key("sort");
    let heading = row()
        .w_full()
        .items_center()
        .gap(8.0)
        .child(text(s.filter_title()).font(style(k.ty.ui_medium, 15.0, 650.0)).color(c.text_base).truncate().shrink())
        .child(text(papers.len().to_string()).font(k.ty.small).color(c.text_faint))
        .child(el_spacer())
        .child(if s.hits.is_some() { text("by relevance").font(k.ty.small).color(c.text_faint) } else { sort });
    let rows: El = if papers.is_empty() { empty(s, k) } else { papers.iter().fold(col().w_full().gap(2.0), |acc, p| acc.child(paper_row(s, p, k))) };
    col()
        .key("list-pane")
        .w(WIDTH)
        .h_full()
        .min_h(0.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], c.border_weak)
        .child(col().w_full().px(14.0).pt(14.0).pb(10.0).gap(10.0).child(add_bar(s, k)).child(search_bar(s, k)).child(heading))
        .child(col().key("paper-list").w_full().grow(1.0).min_h(0.0).px(8.0).pb(12.0).scroll(ScrollSpec::default()).child(rows))
}

pub fn el_spacer() -> El {
    rune::el().grow(1.0)
}

/// Clear the search box (Escape).
pub fn clear_search(s: &mut App) {
    s.search = TextEdit::new("");
    s.search_changed();
}
