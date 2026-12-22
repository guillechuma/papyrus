//! The middle column: add a paper, search, and the list of papers.

use crate::state::{App, Filter, Page, Sort};
use crate::theme::{GLYPH, GLYPH_LARGE, GLYPH_SMALL, glyph, citation, g, gbtn, icon, read_glyph, status_look};
use papyrus_core::{Paper, ReadState, Status};
use rune_kit::{Combobox, ComboboxOption};
use rune::{El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

/// The list gives way to the paper in a narrow window.
fn width(s: &App) -> f32 {
    (s.width.get() * 0.34).clamp(310.0, 390.0)
}

fn add_bar(s: &App, k: &Kit) -> El {
    let submit = |s: &mut App, tx: &mut Tx| {
        s.submit_add();
        // On a phone the box goes away, and the keyboard with it.
        if s.compact.get() {
            tx.blur();
        }
    };
    let input = TextInput::new(&s.add)
        .placeholder("DOI, arXiv id or link")
        .input_mode(rune::InputMode::Url)
        .autocorrect(false)
        .on_edit(|s: &mut App| &mut s.add)
        .on_submit(submit)
        .build(k)
        .key("add-input")
        .grow(1.0)
        .shrink();
    let add = Button::new("Add").variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).on_press(submit).build(k).key("add-btn");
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
    // On a phone the list and the paper never show together.
    let selected = s.selected == Some(p.id) && !s.compact.get();
    let c = &k.c;
    let id = p.id;
    let picking = s.compare_mode;
    let picked = s.compare_sel.contains(&p.id);
    let title = text(p.display_title().to_owned()).font(crate::theme::item(k)).color(c.text_base).wrap().max_lines(2);
    let mut top = row().w_full().gap(6.0);
    if picking {
        top = top.child(text(if picked { g::CHECK_SQUARE } else { g::SQUARE_O }).font(glyph(GLYPH, k)).color(if picked { c.text_accent } else { c.icon_muted }).mt(1.0));
    }
    top = top.child(col().grow(1.0).shrink().child(title));
    if p.starred {
        top = top.child(text(g::STAR).font(glyph(GLYPH_SMALL, k)).color(c.text_accent));
    }
    // Reading and read are worth a glance; "to read" is the default and would be noise.
    if matches!(p.read_state, ReadState::Reading | ReadState::Read) {
        top = top.child(text(read_glyph(p.read_state)).font(glyph(GLYPH_SMALL, k)).color(if p.read_state == ReadState::Reading { c.text_accent } else { c.icon_faint }).help(p.read_state.label()));
    }
    // Faint ink is too faint on the selected row's fill.
    let quiet = if picked || selected && !picking { c.text_muted } else { c.text_faint };
    let mut foot = row().w_full().gap(4.0).items_center().mt(2.0).clip_soft(0.0);
    if p.status != Status::Ready {
        let (color, glyph) = status_look(p.status, k);
        let label = if p.status.busy() { s.progress_line(p) } else { p.status.label().to_string() };
        foot = foot.child(icon(glyph, GLYPH_SMALL, color, k)).child(text(label).font(k.ty.small).color(color).truncate().shrink());
    } else {
        // Tags as plain words: the list is for scanning titles, not for chrome.
        let shown: Vec<String> = p.tags.iter().take(3).map(|t| format!("#{t}")).collect();
        if !shown.is_empty() {
            let more = if p.tags.len() > 3 { format!("  +{}", p.tags.len() - 3) } else { String::new() };
            foot = foot.child(text(format!("{}{more}", shown.join(" "))).font(k.ty.small).color(quiet).truncate().shrink());
        }
    }
    let row_el = col()
        .key(format!("paper-{}", p.id))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(4.0)
        .radius(k.radius.sm)
        .fill(if selected && !picking || picked { crate::theme::selected(k) } else { rune::Color::TRANSPARENT })
        .hover_fill(if selected && !picking || picked { crate::theme::selected(k) } else { c.hover })
        .role(if picking { "checkbox" } else { "listitem" })
        .checked(picked)
        .label(p.display_title().to_owned())
        .focusable(true)
        .on_press(move |s: &mut App| {
            if s.compare_mode {
                s.toggle_compare(id);
                return;
            }
            s.save_notes();
            s.open_paper(id);
        })
        .child(top)
        .child(text(citation(p)).font(k.ty.small).color(c.text_muted).truncate())
        .child(foot);
    crate::theme::mark(row_el, &s.search_terms(), k)
}

fn empty(s: &App, k: &Kit) -> El {
    if s.snap.papers.is_empty() && s.compact.get() {
        let hint = format!("Paste a DOI, an arXiv id or a link above, choose PDFs, or share a PDF to Papyrus from another app. {} reads each one and its digest shows up here.", s.reader());
        return col().w_full().px(12.0).py(24.0).gap(8.0).child(text("Start your library").font(k.ty.ui_medium).color(k.c.text_base)).child(text(hint).font(k.ty.ui).color(k.c.text_muted).wrap());
    }
    if s.snap.papers.is_empty() {
        // The detail pane explains how to start; don't say it twice.
        return text("No papers yet").font(k.ty.small).color(k.c.text_faint).px(12.0).py(10.0);
    }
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
        .child(text(g::SCROLL).font(glyph(GLYPH_LARGE, k)).color(k.c.text_faint))
        .child(text(title).font(k.ty.ui_medium).color(k.c.text_muted))
        .child(text(hint).font(k.ty.small).color(k.c.text_faint).wrap().align(rune::Align::Center))
}

/// Narrow the list by reading status or tag: what the sidebar has no row for.
fn filter_menu(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    const MANAGE: &str = "manage-tags";
    let count = |f: &dyn Fn(&Paper) -> bool| s.snap.papers.iter().filter(|p| f(p)).count();
    let read = Filter::Reading(ReadState::Read);
    let mut options = vec![(crate::place::filter_name(&read), read.clone(), format!("Read by me  {}", count(&|p| p.read_state == ReadState::Read)))];
    for (f, status) in [(Filter::NeedsPdf, Status::NeedsPdf), (Filter::Unread, Status::Unread)] {
        let n = count(&|p| p.status == status);
        if n > 0 {
            options.push((crate::place::filter_name(&f), f, format!("{}  {n}", status.label())));
        }
    }
    options.extend(s.snap.tags.iter().map(|t| {
        let f = Filter::Tag(t.tag.clone());
        (crate::place::filter_name(&f), f, format!("#{}  {}", t.tag, t.count))
    }));
    let current = options.iter().find(|(_, f, _)| *f == s.filter).map(|(id, ..)| id.clone());
    let mut shown: Vec<ComboboxOption> = options.iter().map(|(id, _, label)| ComboboxOption::new(id.clone(), label.clone())).collect();
    if !s.snap.tags.is_empty() {
        shown.push(ComboboxOption::new(MANAGE, "Manage tags…"));
    }
    Combobox::new("filter-menu", &s.filter_combo, &shown, |s: &mut App| &mut s.filter_combo)
        .label("Filter the list")
        .trigger(gbtn(g::FILTER, "Filter by tag or reading status", k).fill(if current.is_some() { crate::theme::selected(k) } else { rune::Color::TRANSPARENT }).key("filter-btn"))
        .current(current.as_deref())
        .search_placeholder("Find a tag…")
        .max_height(360.0)
        .menu_min_width(260.0)
        .on_choose(move |s: &mut App, id: &str, _: &mut Tx| {
            if id == MANAGE {
                s.go(Page::Tags);
            } else if let Some((_, f, _)) = options.iter().find(|(x, ..)| x == id) {
                s.set_filter(f.clone());
            }
        })
        .build(k, layer)
}

pub fn list(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let c = &k.c;
    let papers = s.visible();
    // One small label that cycles the order, so the list's name keeps its room.
    let (label, next) = match s.sort {
        Sort::Added => ("added", Sort::Year),
        Sort::Year => ("year", Sort::Title),
        Sort::Title => ("title", Sort::Added),
    };
    let sort = row()
        .gap(4.0)
        .items_center()
        .px(6.0)
        .h(if k.touch_controls() { 44.0 } else { 21.0 })
        .radius(k.radius.sm)
        .hover_fill(c.layer_01)
        .child(text(label).font(k.ty.small).color(c.text_faint))
        .child(text(g::SORT).font(glyph(GLYPH_SMALL, k)).color(c.text_faint))
        .role("button")
        .help("Change the order: date added, year, title")
        .on_press(move |s: &mut App| s.sort = next)
        .key("sort");
    let heading = row()
        .w_full()
        .items_center()
        .gap(if s.compact.get() { 2.0 } else { 4.0 })
        // On a phone the bar above names the list.
        .children((!s.compact.get()).then(|| text(s.filter_title()).font(crate::theme::section(k)).color(c.text_base).truncate().shrink()))
        .child(text(if s.compact.get() { format!("{} paper{}", papers.len(), if papers.len() == 1 { "" } else { "s" }) } else { papers.len().to_string() }).font(k.ty.small).color(c.text_faint))
        // A filter the sidebar has no row for is cleared here.
        .children(matches!(s.filter, Filter::Tag(_) | Filter::Reading(ReadState::Read) | Filter::NeedsPdf | Filter::Unread).then(|| gbtn(g::TIMES, "Show all papers", k).on_press(|s: &mut App| s.set_filter(Filter::All)).key("filter-clear")))
        .child(el_spacer())
        .child(if s.hits.is_some() { text("by relevance").font(k.ty.small).color(c.text_faint) } else if papers.len() < 2 { rune::el() } else { sort });
    let heading = if s.snap.papers.len() >= 2 {
        heading.child(filter_menu(s, k, layer)).child(gbtn(g::COLUMNS, if s.compare_mode { "Stop picking papers to compare" } else { "Compare papers side by side" }, k)
                .fill(if s.compare_mode { c.layer_03 } else { rune::Color::TRANSPARENT })
                .on_press(|s: &mut App| {
                    s.compare_mode = !s.compare_mode;
                    if s.compare_mode && s.compare_sel.is_empty() {
                        if let Some(id) = s.selected {
                            s.compare_sel.push(id);
                        }
                    }
                })
                .key("compare-toggle"))
    } else {
        heading
    };
    // Export what the list shows: a collection, a tag, a search, or everything.
    let heading = if papers.is_empty() {
        heading
    } else {
        let ids: Vec<i64> = papers.iter().map(|p| p.id).collect();
        let name = s.filter_title();
        let help = format!("Export the {} paper{} shown", ids.len(), if ids.len() == 1 { "" } else { "s" });
        heading.child(gbtn(g::SHARE, &help, k).on_press(move |s: &mut App, tx: &mut Tx| s.export(Some(ids.clone()), &name, tx)).key("export-shown"))
    };
    // Imported papers wait for the person: read them all in one go from here.
    let unread: Vec<i64> = papers.iter().filter(|p| p.status == Status::Unread).map(|p| p.id).collect();
    let heading = if matches!(s.filter, Filter::Unread | Filter::Attention) && !unread.is_empty() {
        let ids = unread;
        let n = ids.len();
        col().w_full().gap(8.0).child(heading).child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(text(if n == 1 { format!("{} can read the one not read yet.", s.reader()) } else { format!("{n} not read yet. {} reads them one after another{}.", s.reader(), if n > 10 { ", which takes a while" } else { "" }) }).font(k.ty.small).color(c.text_muted).wrap().shrink().grow(1.0))
                .child(
                    Button::new(if n == 1 { "Read it".to_string() } else { format!("Read all {n}") })
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .on_press(move |s: &mut App| s.send(crate::worker::Cmd::Read(ids.clone())))
                        .build(k)
                        .key("read-all"),
                ),
        )
    } else {
        heading
    };
    let rows: El = if papers.is_empty() { empty(s, k) } else { papers.iter().fold(col().w_full().gap(2.0), |acc, p| acc.child(paper_row(s, p, k))) };
    let compact = s.compact.get();
    let pane = col().key("list-pane").h_full().min_h(0.0);
    // A phone's list fills it, and adding is behind the bar's + once there are papers.
    let pane = if compact { pane.w_full() } else { pane.w(width(s)).border_sides([0.0, 1.0, 0.0, 0.0], c.border_weak) };
    let adding = !compact || s.add_open || s.snap.papers.is_empty();
    let mut pane = pane
        .child(col().w_full().px(12.0).pt(12.0).pb(10.0).gap(10.0).children(adding.then(|| add_bar(s, k))).child(search_bar(s, k)).child(heading))
        .child(col().key("paper-list").w_full().grow(1.0).min_h(0.0).px(12.0).pb(12.0).scroll(ScrollSpec::default()).child(rows));
    if s.compare_mode {
        pane = pane.child(compare_bar(s, k));
    }
    pane
}

/// The bar under the list while picking papers to compare.
fn compare_bar(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let n = s.compare_sel.len();
    let hint = match n {
        0 => "Pick papers to compare".to_string(),
        1 => "Pick at least one more".to_string(),
        n => format!("{n} papers picked"),
    };
    col()
        .key("compare-bar")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .fill(c.layer_01)
        .border_sides([1.0, 0.0, 0.0, 0.0], c.border_weak)
        .child(row().w_full().gap(8.0).items_center().child(icon(g::COLUMNS, GLYPH, c.text_accent, k)).child(text(hint).font(k.ty.ui_medium).color(c.text_base).truncate().shrink()))
        .child(
            TextInput::new(&s.compare_focus)
                .placeholder("Focus (optional), e.g. small sample sizes")
                .on_edit(|s: &mut App| &mut s.compare_focus)
                .on_submit(|s: &mut App, _: &mut Tx| s.start_compare())
                .build(k)
                .key("compare-focus")
                .w_full(),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(Button::new("Compare").variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).disabled(n < 2).on_press(|s: &mut App| s.start_compare()).build(k).key("compare-go"))
                .child(Button::new("Clear").variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(|s: &mut App| s.compare_sel.clear()).build(k).key("compare-clear"))
                .child(el_spacer())
                .child(Button::new("Done").variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(|s: &mut App| s.compare_mode = false).build(k).key("compare-done")),
        )
}

pub fn el_spacer() -> El {
    rune::el().grow(1.0)
}

/// Clear the search box (Escape).
pub fn clear_search(s: &mut App) {
    s.search = TextEdit::new("");
    s.search_changed();
}
