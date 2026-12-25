//! The middle column: add a paper, search, and the list of papers.

use crate::state::{App, Filter, Page, Sort};
use crate::theme::{Control, GLYPH, GLYPH_LARGE, GLYPH_SMALL, glyph, citation, g, gbtn, icon, read_glyph, status_look};
use papyrus_core::{Paper, ReadState, Status};
use rune_kit::{Combobox, ComboboxOption};
use rune::{El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, row, text};
use crate::worker::Cmd;
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput, MenuItem};

fn add_bar(s: &App, k: &Kit) -> El {
    let submit = |s: &mut App, tx: &mut Tx| {
        s.submit_add();
        // On a phone the keyboard goes away.
        if s.compact.get() {
            tx.blur();
        }
    };
    let input = TextInput::new(&s.add)
        .label("Add a paper by title, DOI or link")
        .placeholder("Title, DOI or link")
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
        .label("Add PDF files")
        .key("open-pdf-btn");
    row().w_full().gap(6.0).items_center().child(input).child(add).child(open)
}

/// What a search for a paper to add found, in the list's place.
fn found(s: &App, find: &crate::state::Find, k: &Kit) -> El {
    let c = &k.c;
    let note = |t: String| text(t).font(k.ty.ui).color(c.text_muted).wrap().px(12.0).py(10.0);
    let hits = match &find.found {
        None => return row().gap(8.0).items_center().px(12.0).py(10.0).child(rune_kit::Spinner::new().build(k)).child(text("Looking for it…").font(k.ty.ui).color(c.text_muted)),
        Some(Err(e)) => return note(format!("{e}. You can still paste a DOI or a link.")),
        Some(Ok(hits)) if hits.is_empty() => return note("No paper found. Check the spelling, try fewer words, or paste its DOI or link.".into()),
        Some(Ok(hits)) => hits,
    };
    let mut out = col().w_full().gap(2.0);
    for (i, f) in hits.iter().enumerate() {
        let have = s.have(f);
        let ident = f.ident.clone();
        let from = [f.date.get(..4).unwrap_or_default(), &f.source].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
        let (glyph, act, ink) = if have.is_some() { (g::CHECK_SQUARE, "In your library", c.text_muted) } else { (g::PLUS, "Add", c.text_accent) };
        out = out.child(
            col()
                .key(format!("found-{i}"))
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(4.0)
                .radius(k.radius.sm)
                .hover_fill(c.hover)
                .role("button")
                .label(format!("{act}: {}", f.title))
                .keyboard(k)
                .on_press(move |s: &mut App| match have {
                    Some(id) => {
                        s.close_find();
                        s.save_notes();
                        s.open_paper(id);
                    }
                    None => s.add_found(ident.clone()),
                })
                .child(text(f.title.clone()).font(crate::theme::item(k)).color(c.text_base).wrap().max_lines(3))
                .child(text(short_authors(&f.authors)).font(k.ty.small).color(c.text_muted).truncate())
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .items_center()
                        .child(text(from).font(k.ty.small).color(c.text_faint).truncate().shrink().grow(1.0))
                        .child(text(format!("{glyph} {act}")).font(k.ty.small_medium).color(ink)),
                ),
        );
    }
    out
}

/// The first three authors, and that there are more.
fn short_authors(all: &str) -> String {
    let names: Vec<&str> = all.split(", ").collect();
    if names.len() > 3 { format!("{} and {} more", names[..3].join(", "), names.len() - 3) } else { all.to_string() }
}

fn search_bar(s: &App, k: &Kit) -> El {
    TextInput::new(&s.search)
        .label("Search papers and tags")
        .placeholder(format!("{}  Search papers and tags…", g::SEARCH))
        .on_edit(|s: &mut App| &mut s.search)
        .on_change(|s: &mut App, _: &mut Tx| s.search_changed())
        .on_submit(|s: &mut App, _: &mut Tx| s.search_changed())
        .build(k)
        .key("search-input")
        .w_full()
}

/// An entry with a two-line title and marks. Shorter ones are as tall, so the list keeps an even step.
const ENTRY_HEIGHT: f32 = 92.0;

fn paper_row(s: &App, p: &Paper, k: &Kit) -> El {
    // On a phone the list and the paper never show together.
    let selected = s.selected == Some(p.id) && !s.compact.get();
    let c = &k.c;
    let id = p.id;
    let picking = s.selecting;
    let menu_open = s.row_menu.is_some_and(|(of, _)| of == id);
    let picked = s.picked.contains(&p.id);
    let title = text(p.display_title().to_owned()).font(crate::theme::item(k)).color(c.text_base).wrap().max_lines(2);
    let mut top = row().w_full().gap(6.0);
    if picking {
        top = top.child(text(if picked { g::CHECK_SQUARE } else { g::SQUARE_O }).font(glyph(GLYPH, k)).color(if picked { c.text_accent } else { c.icon_muted }).mt(1.0));
    }
    top = top.child(col().grow(1.0).shrink().child(title));
    // The marks sit beside the citation, so every title has the same width.
    let mut cite = row().w_full().gap(6.0).items_center().child(text(citation(p)).font(k.ty.small).color(c.text_muted).truncate().shrink().grow(1.0));
    if p.starred {
        cite = cite.child(text(g::STAR).font(glyph(GLYPH_SMALL, k)).color(c.text_accent));
    }
    // Reading and read are worth a glance; "to read" is the default and would be noise.
    if matches!(p.read_state, ReadState::Reading | ReadState::Read) {
        cite = cite.child(text(read_glyph(p.read_state)).font(glyph(GLYPH_SMALL, k)).color(if p.read_state == ReadState::Reading { c.text_accent } else { c.icon_faint }).help(p.read_state.label()));
    }
    // Faint ink is too faint on the selected row's fill.
    let active = picked || selected && !picking;
    let quiet = if active { c.text_muted } else { c.text_faint };
    let in_text = s.text_hits.contains(&id);
    let has_footer = p.status != Status::Ready || !p.tags.is_empty() || in_text;
    let mut foot = row().w_full().gap(4.0).items_center().mt(2.0).clip_soft(0.0);
    if p.status != Status::Ready {
        let (color, glyph) = status_look(p.status, k);
        let label = if p.status.busy() { s.progress_line(p) } else { p.status.label().to_string() };
        foot = foot.child(icon(glyph, GLYPH_SMALL, color, k)).child(text(label).font(k.ty.small).color(color).truncate().shrink());
    } else if in_text {
        // Why it is here, as nothing else on the row or in its reading may show the words.
        foot = foot.child(icon(g::FILE_TEXT, GLYPH_SMALL, quiet, k)).child(text("Found in the full text").font(k.ty.small).color(quiet).truncate().shrink());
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
        .min_h(ENTRY_HEIGHT)
        .justify_center()
        .pl(10.0)
        .pr(12.0)
        .py(8.0)
        .gap(4.0)
        .radius(k.radius.sm)
        .border_sides([0.0, 0.0, 0.0, 2.0], if active { c.text_accent } else { rune::Color::TRANSPARENT })
        .fill(if active { crate::theme::selected(k) } else if menu_open { c.hover } else { rune::Color::TRANSPARENT })
        .hover_fill(if active { crate::theme::selected(k) } else { c.hover })
        .role(if picking { "checkbox" } else { "listitem" })
        .checked(picked)
        .focus_selected(selected)
        .a11y_selected(if picking { picked } else { selected })
        .label([p.display_title(), &citation(p), p.status.label()].into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>().join(", "))
        .help(p.display_title().to_owned())
        .keyboard(k)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            if s.selecting {
                s.toggle_picked(id);
                return;
            }
            s.save_notes();
            s.open_paper(id);
            if s.paper_alone() && tx.focus_visible() {
                tx.focus("back-to-list", true);
            }
        })
        // A right click, or a finger held on it.
        .on_secondary_press(move |s: &mut App, at, _| s.row_menu = (!s.selecting).then_some((id, at)))
        .child(top)
        .child(cite)
        .children(has_footer.then_some(foot));
    crate::theme::mark(row_el, &s.search_terms(), k)
}

/// `rows` with the menu of the paper that was right-clicked, or held.
fn with_menu(s: &App, rows: El, k: &Kit, layer: &mut Vec<El>) -> El {
    let open = s.row_menu.and_then(|(id, at)| Some((s.paper(id)?, at)));
    let mut menu = rune_kit::context_menu("paper-menu", rows, open.map(|(_, at)| at)).label("Paper actions").min_width(210.0).on_close(|s: &mut App| s.row_menu = None);
    if let Some((p, _)) = open {
        let (id, starred, read) = (p.id, p.starred, p.read_state == ReadState::Read);
        menu = menu
            .item(MenuItem::new(if starred { "Unstar" } else { "Star" }).on_select(move |s: &mut App| {
                s.row_menu = None;
                s.send(Cmd::Star(id, !starred));
            }))
            .item(MenuItem::new(if read { "Clear the read mark" } else { "Mark as read" }).on_select(move |s: &mut App| {
                s.row_menu = None;
                s.send(Cmd::SetReadState(id, if read { ReadState::None } else { ReadState::Read }));
            }))
            .item(MenuItem::new("Select").on_select(move |s: &mut App| {
                s.row_menu = None;
                s.set_selecting(true);
                s.toggle_picked(id);
            }))
            .separator()
            .item(MenuItem::new("Remove from library").danger(true).on_select(move |s: &mut App| {
                s.row_menu = None;
                s.remove_papers(vec![id]);
            }));
    }
    menu.build(k, layer)
}

/// A paper on its way to the home base, which has no entry yet: a big PDF takes a while to send.
fn adding_row(s: &App, i: usize, what: &str, k: &Kit) -> El {
    let c = &k.c;
    let (glyph, color, line) = if s.home.error.is_some() { (g::WARN, c.warning.icon, "Waiting for the home base") } else { (g::UPLOAD, c.text_accent, "Sending to the home base…") };
    col()
        .key(format!("adding-{i}"))
        .w_full()
        .min_h(ENTRY_HEIGHT)
        .px(12.0)
        .py(10.0)
        .gap(4.0)
        .role("listitem")
        .label(format!("{what}: {line}"))
        .child(text(what.to_owned()).font(k.ty.ui_medium).color(c.text_muted).truncate())
        .child(el_spacer())
        .child(row().w_full().gap(6.0).items_center().child(icon(glyph, GLYPH_SMALL, color, k)).child(text(line).font(k.ty.small).color(color).truncate().shrink()))
}

fn empty(s: &App, k: &Kit) -> El {
    if let Some(why) = &s.not_opened {
        // Beside the list, the detail pane says it.
        let why = if s.compact.get() { format!("Papyrus couldn't open your library. {why}") } else { String::new() };
        return text(why).font(k.ty.ui).color(k.c.text_base).wrap().px(12.0).py(24.0);
    }
    if s.snap.papers.is_empty() && s.compact.get() {
        let hint = format!("Type a paper's title above, or paste its DOI or link. You can also choose PDFs, or share a PDF to Papyrus from another app. {} reads each one and its digest shows up here.", s.reader());
        return col().w_full().px(12.0).py(24.0).gap(8.0).child(text("Start your library").font(k.ty.ui_medium).color(k.c.text_base)).child(text(hint).font(k.ty.ui).color(k.c.text_muted).wrap());
    }
    if s.snap.papers.is_empty() {
        // The detail pane explains how to start; don't say it twice.
        return text("No papers yet").font(k.ty.small).color(k.c.text_faint).px(12.0).py(10.0);
    }
    let (title, hint) = if s.snap.papers.is_empty() {
        ("Your library is empty", "Type a title or paste a DOI above, or drop PDFs anywhere in the window.")
    } else if s.hits.is_some() {
        ("No matches", "Try other words: search covers titles, authors, tags, readings, your notes and the full texts.")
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
        .h(if k.touch_controls() { 44.0 } else { 24.0 })
        .radius(k.radius.sm)
        .hover_fill(c.layer_01)
        .child(text(label).font(k.ty.small).color(c.text_faint))
        .child(text(g::SORT).font(glyph(GLYPH_SMALL, k)).color(c.text_faint))
        .role("button")
        .keyboard(k)
        .label(format!("Sort papers, currently by {label}"))
        .help("Change the order: date added, year, title")
        .on_press(move |s: &mut App| s.sort = next)
        .key("sort");
    let heading = row()
        .w_full()
        .items_center()
        .gap(if s.compact.get() { 2.0 } else { 6.0 })
        // On a phone the bar above names the list.
        .children((!s.compact.get()).then(|| text(s.filter_title()).font(crate::theme::section(k)).color(c.text_base).truncate().shrink()))
        .child(text(if s.compact.get() { format!("{} paper{}", papers.len(), if papers.len() == 1 { "" } else { "s" }) } else { papers.len().to_string() }).font(k.ty.small).color(c.text_faint))
        // A filter the sidebar has no row for is cleared here.
        .children(matches!(s.filter, Filter::Tag(_) | Filter::Reading(ReadState::Read) | Filter::NeedsPdf | Filter::Unread).then(|| gbtn(g::TIMES, "Show all papers", k).on_press(|s: &mut App| s.set_filter(Filter::All)).key("filter-clear")))
        .child(el_spacer())
        .child(if s.hits.is_some() { text("by relevance").font(k.ty.small).color(c.text_faint) } else if papers.len() < 2 { rune::el() } else { sort });
    let heading = if s.snap.papers.len() >= 2 {
        heading.child(filter_menu(s, k, layer)).child(gbtn(g::CHECK_SQUARE, if s.selecting { "Stop selecting" } else { "Select papers to compare or remove" }, k)
                .fill(if s.selecting { c.layer_03 } else { rune::Color::TRANSPARENT })
                .on_press(|s: &mut App| s.set_selecting(!s.selecting))
                .key("select-toggle"))
    } else {
        heading
    };
    // Export what the list shows: a collection, a tag, a search, or everything.
    let heading = if papers.is_empty() {
        heading
    } else {
        let name = s.filter_title();
        let help = format!("Export the {} paper{} shown", papers.len(), if papers.len() == 1 { "" } else { "s" });
        heading.child(gbtn(g::SHARE, &help, k).on_press(move |s: &mut App, tx: &mut Tx| {
            let ids = s.visible().iter().map(|p| p.id).collect();
            s.export(Some(ids), &name, tx);
        }).key("export-shown"))
    };
    // Imported papers wait for the person: read them all in one go from here.
    let unread: Vec<i64> = if matches!(s.filter, Filter::Unread | Filter::Attention) {
        papers.iter().filter(|p| p.status == Status::Unread).map(|p| p.id).collect()
    } else {
        Vec::new()
    };
    let heading = if !unread.is_empty() {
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
    let adding: &[String] = if s.filter == Filter::All && s.hits.is_none() && s.on_home_base() { &s.home.adding } else { &[] };
    let rows: El = if papers.is_empty() && adding.is_empty() {
        empty(s, k)
    } else {
        let coming = adding.iter().enumerate().fold(col().w_full().gap(2.0), |acc, (i, what)| acc.child(adding_row(s, i, what, k)));
        // The viewport can reveal an unmounted paper by key (palette, keyboard jumps).
        let ids: std::rc::Rc<[i64]> = papers.iter().map(|p| p.id).collect();
        let keys = ids.clone();
        let order = ids.clone();
        let kit = k.clone();
        let rows = col().key("paper-rows").role("list").label("Papers").focus_group().w_full().gap(2.0).growth(rune::GrowthSpec::default())
            .virtual_rows(
                ids.len(),
                ENTRY_HEIGHT,
                move |_: &App, i| format!("paper-{}", keys[i]).into(),
                move |s: &App, i| s.paper(ids[i]).map_or_else(rune::el, |p| paper_row(s, p, &kit)),
            )
            .virtual_rows_version(&*order)
            // Actions such as star and remove must target the row reached by keyboard.
            // Selecting isn't opening: a narrow window stays on the list until Return.
            .on_focus_group_move(move |s: &mut App, mv, _| {
                if !s.selecting && let Some(&id) = order.get(mv.index) {
                    s.select(id);
                }
            });
        coming.child(rows)
    };
    let rows = with_menu(s, rows, k, layer);
    let compact = s.compact.get();
    let pane = col().key("list-pane").h_full().min_h(0.0);
    // A phone's list fills it, and adding is behind the bar's + once there are papers.
    let pane = if compact || s.single_pane() { pane.w_full() } else { pane.w(s.list_width()).border_sides([0.0, 1.0, 0.0, 0.0], c.border_weak) };
    let adding = !compact || s.add_open || s.snap.papers.is_empty();
    if let Some(find) = &s.find {
        let heading = row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(text(format!("Matches for “{}”", find.query)).font(k.ty.ui_medium).color(c.text_base).truncate().shrink().grow(1.0))
            .child(Button::new("Cancel").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut App| s.close_find()).build(k).key("find-close"));
        return pane
            .child(col().w_full().px(12.0).pt(12.0).pb(10.0).gap(10.0).child(add_bar(s, k)).child(heading))
            .child(col().key("found-list").w_full().grow(1.0).min_h(0.0).px(12.0).pb(12.0).scroll(ScrollSpec::default()).child(found(s, find, k)));
    }
    let mut pane = pane
        .child(col().w_full().px(12.0).pt(12.0).pb(8.0).gap(8.0).children(adding.then(|| add_bar(s, k))).child(search_bar(s, k)).child(heading))
        .child(col().key("paper-list").w_full().grow(1.0).min_h(0.0).px(12.0).pb(12.0).scroll(ScrollSpec::default())
            .on_mount(|s: &mut App, tx: &mut Tx| {
                if s.list_scroll.get() > 0.0 {
                    tx.scroll_to("paper-list", 0.0, s.list_scroll.get());
                }
            })
            .on_scroll_offset({
                let at = s.list_scroll.clone();
                move |p: rune::ScrollPos| at.set(p.offset[1])
            }).child(rows));
    if s.selecting {
        pane = pane.child(select_bar(s, &papers, k));
    }
    pane
}

/// The bar under the list while papers are picked, to compare or remove them.
fn select_bar(s: &App, shown: &[&Paper], k: &Kit) -> El {
    let c = &k.c;
    let n = s.picked.len();
    // Another search or collection may show since: what isn't in sight is counted out loud.
    let hidden = s.picked.iter().filter(|id| !shown.iter().any(|p| p.id == **id)).count();
    let line = match (n, hidden) {
        (0, _) => "Select papers in the list".to_string(),
        (n, 0) => format!("{n} selected"),
        (n, h) => format!("{n} selected, {h} not shown here"),
    };
    let button = |label: &str, variant| Button::new(label.to_string()).variant(variant).control_size(ControlSize::Regular);
    let mut head = row().w_full().gap(8.0).items_center().child(text(line).font(k.ty.ui_medium).color(c.text_base).truncate().shrink().grow(1.0));
    if n == 0 && !s.snap.comparisons.is_empty() {
        head = head.child(
            Button::new("Saved comparisons").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut App| {
                s.set_selecting(false);
                s.compare = None;
                s.go(Page::Compare);
            }).build(k).key("saved-comparisons"),
        );
    } else if n > 0 {
        head = head.child(Button::new("Clear").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut App| s.picked.clear()).build(k).key("select-clear"));
    }
    let focus = (n >= 2).then(|| {
        TextInput::new(&s.compare_focus)
            .label("Comparison focus (optional)")
            .placeholder("Compare on (optional), e.g. sample sizes")
            .on_edit(|s: &mut App| &mut s.compare_focus)
            .on_submit(|s: &mut App, _: &mut Tx| s.start_compare())
            .build(k)
            .key("compare-focus")
            .w_full()
    });
    col()
        .key("select-bar")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .fill(c.layer_01)
        .border_sides([1.0, 0.0, 0.0, 0.0], c.border_weak)
        .child(head)
        .children(focus)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(button("Compare", ButtonVariant::Contrast).disabled(n < 2).on_press(|s: &mut App| s.start_compare()).build(k).key("compare-go"))
                .child(button("Remove", ButtonVariant::Outline).disabled(n == 0).on_press(|s: &mut App| s.remove_picked()).build(k).key("remove-picked"))
                .child(el_spacer())
                .child(button("Done", ButtonVariant::Ghost).on_press(|s: &mut App| s.set_selecting(false)).build(k).key("select-done")),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::undo::Undoable;
    use crate::worker::{Snapshot, Worker};
    use rune::{Env, Runtime, TouchPhase};
    use std::sync::mpsc::{Receiver, channel};

    struct Window {
        rt: Runtime<App>,
        cmds: Receiver<Cmd>,
        now: f64,
    }

    impl Window {
        fn new(size: (f32, f32)) -> Window {
            let paper = |id| Paper { id, key: format!("p{id}"), title: format!("Paper {id}"), status: Status::Ready, ..Paper::default() };
            let mut s = App::new("/nowhere".into(), Snapshot { papers: (1..=4).map(paper).collect(), ..Snapshot::default() });
            let ((tx, cmds), (_, rx)) = (channel(), channel());
            s.worker = Some(Worker { tx, rx });
            let mut w = Window { rt: Runtime::new(s, crate::ui::view, size, Env::new(false, 2.0)), cmds, now: 0.0 };
            w.wait(1.0);
            w
        }

        fn wait(&mut self, secs: f64) {
            for _ in 0..(secs * 60.0) as usize {
                self.now += 1.0 / 60.0;
                let now = self.now;
                self.rt.update(|s, tx| {
                    crate::poll(s, now, tx);
                });
                self.rt.frame(1.0 / 60.0);
            }
        }

        fn at(&self, key: &str) -> (f32, f32) {
            self.rt.find(key).unwrap_or_else(|| panic!("no {key}"))
        }

        fn press(&mut self, key: &str) {
            let (x, y) = self.at(key);
            self.rt.pointer_down(x, y);
            self.rt.pointer_up(x, y);
            self.wait(0.5);
        }

        /// A finger on `key` for `secs`, moving `by` down before it lifts.
        fn finger(&mut self, key: &str, secs: f64, by: f32) {
            let (x, y) = self.at(key);
            self.rt.touch(1, TouchPhase::Started, x, y, self.now);
            self.wait(0.05);
            if by != 0.0 {
                self.rt.touch(1, TouchPhase::Moved, x, y + by, self.now);
            }
            self.wait(secs);
            self.rt.touch(1, TouchPhase::Ended, x, y + by, self.now);
            self.wait(0.5);
        }

        fn deleted(&self) -> Vec<Vec<i64>> {
            self.cmds.try_iter().filter_map(|c| if let Cmd::Delete(ids) = c { Some(ids) } else { None }).collect()
        }
    }

    #[test]
    fn desktop_controls_pass_the_structural_accessibility_audit() {
        let mut w = Window::new((1200.0, 800.0));
        w.rt.update(|s, _| {
            s.snap.papers[0].summary = Some(Default::default());
            s.snap.papers[0].tags = vec!["science".into()];
            s.open_paper(1);
            s.snap.feeds.push(papyrus_core::Feed { id: 8, query: "Genomics".into(), unseen: 3, ..Default::default() });
            s.snap.feed.items.push(papyrus_core::FeedItem { id: 3, feed_id: 8, title: "Genome".into(), ..Default::default() });
        });
        for page in [Page::Library, Page::Feed, Page::Settings, Page::Ask] {
            w.rt.update(|s, _| s.page = page);
            w.wait(0.3);
            let issues = w.rt.a11y_audit();
            assert!(issues.is_empty(), "{page:?}: {issues:?}");
            if page == Page::Library {
                let tree = w.rt.accessibility_tree();
                for label in ["Search papers and tags", "Add PDF files", "Reading status", "Paper sections"] {
                    assert!(tree.nodes.iter().any(|(_, n)| n.label() == Some(label)), "missing {label}");
                }
            }
        }
        w.rt.update(|s, tx| {
            s.page = Page::Library;
            crate::keys::open_palette(s, tx);
        });
        w.wait(0.5);
        let issues = w.rt.a11y_audit();
        assert!(issues.is_empty(), "Palette: {issues:?}");
        let selected = w.rt.accessibility_tree().nodes.into_iter()
            .filter(|(_, n)| n.is_selected() == Some(true)).count();
        assert_eq!(selected, 1);
    }

    #[test]
    fn phone_paper_controls_have_finger_sized_targets() {
        let mut w = Window::new((393.0, 852.0));
        w.rt.update(|s, _| {
            s.snap.papers[0].summary = Some(Default::default());
            s.open_paper(1);
        });
        w.wait(0.6);
        let tree = w.rt.accessibility_tree();
        for name in ["Overview", "PDF", "Notes", "Star", "Reading", "Read", "Tags and collections"] {
            let bounds = tree.nodes.iter().find(|(_, n)| n.label() == Some(name)).and_then(|(_, n)| n.bounds())
                .unwrap_or_else(|| panic!("no bounds for {name}"));
            assert!(bounds.width() >= 44.0 && bounds.height() >= 44.0, "{name}: {bounds:?}");
        }
    }

    #[test]
    fn help_and_palette_do_not_dispatch_library_removals() {
        let mut w = Window::new((1200.0, 800.0));
        w.rt.update(|s, tx| {
            let remove = rune::KeyEvent {
                key: rune::Key::Backspace,
                mods: rune::Mods { cmd: true, ..Default::default() },
            };
            for palette in [false, true] {
                s.palette_open = palette;
                s.help_open = !palette;
                assert!(!crate::keys::on_key(s, &remove, tx));
                assert!(s.undo.is_none());
            }
        });
    }

    #[test]
    fn keyboard_tabs_and_reading_marks_require_explicit_activation() {
        use crate::state::Tab;
        use rune::{Key, KeyEvent};
        let mut w = Window::new((1200.0, 800.0));
        w.rt.update(|s, tx| {
            s.snap.papers[0].summary = Some(Default::default());
            s.open_paper(1);
            tx.focus("tab-0", false);
        });
        w.wait(0.3);
        let key = |w: &mut Window, key| {
            w.rt.key(KeyEvent { key, mods: Default::default() });
            w.wait(0.15);
        };
        key(&mut w, Key::Right);
        w.rt.update(|_, tx| assert_eq!(tx.focused(), Some("tab-1")));
        assert_eq!(w.rt.state.tab, Tab::Overview);
        key(&mut w, Key::Enter);
        assert_eq!(w.rt.state.tab, Tab::Methods);
        key(&mut w, Key::Left);
        key(&mut w, Key::Enter);
        w.rt.update(|_, tx| tx.focus("read-to-read", false));
        w.wait(0.2);
        key(&mut w, Key::Right);
        w.rt.update(|_, tx| assert_eq!(tx.focused(), Some("read-reading")));
        assert!(!w.cmds.try_iter().any(|c| matches!(c, Cmd::SetReadState(..))));
        key(&mut w, Key::Enter);
        assert!(w.cmds.try_iter().any(|c| matches!(c, Cmd::SetReadState(1, ReadState::Reading))));
    }

    #[test]
    fn keyboard_list_reaches_unmounted_papers_without_opening_them() {
        let mut w = Window::new((900.0, 560.0));
        w.rt.update(|s, tx| {
            s.snap.papers.extend((5..=500).map(|id| Paper { id, key: format!("p{id}"), ..Default::default() }));
            s.snap.indexes = Default::default();
            tx.focus("paper-1", false);
        });
        w.wait(0.2);
        w.rt.key(rune::KeyEvent { key: rune::Key::End, mods: Default::default() });
        w.wait(0.4);
        w.rt.update(|_, tx| assert_eq!(tx.focused(), Some("paper-500")));
        assert!(!w.rt.state.paper_open);
        assert_eq!(w.rt.state.selected, Some(500));
        w.rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: Default::default() });
        w.wait(0.3);
        assert_eq!(w.rt.state.selected, Some(500));
        assert!(w.rt.state.paper_open);
        w.rt.update(|_, tx| assert_eq!(tx.focused(), Some("back-to-list")));
        w.rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: Default::default() });
        w.wait(0.4);
        w.rt.update(|_, tx| assert_eq!(tx.focused(), Some("paper-500")));
    }

    #[test]
    fn pages_are_dark_only_while_the_app_is_and_the_setting_is_on() {
        use reader_rune_view::reader_core::PageTheme;
        let mut w = Window::new((1200.0, 800.0));
        w.rt.update(|s, _| s.page = crate::state::Page::Settings);
        w.wait(0.3);
        w.press("set-dark-pages");
        w.wait(0.3);
        assert!(w.cmds.try_iter().any(|cmd| matches!(cmd, Cmd::SaveConfig(c) if c.dark_pages)));
        assert_eq!(w.rt.state.pdf.page_theme(), PageTheme::Original);
        w.rt.set_system_dark(true);
        w.wait(0.3);
        assert_eq!(w.rt.state.pdf.page_theme(), PageTheme::Night);
        w.rt.update(|s, _| s.toggle_dark_pages());
        w.wait(0.3);
        assert_eq!(w.rt.state.pdf.page_theme(), PageTheme::Original);
    }

    #[test]
    fn prose_picker_previews_and_saves_each_choice_locally() {
        use papyrus_core::ProseFont;
        let mut w = Window::new((1200.0, 800.0));
        w.rt.update(|s, _| s.page = crate::state::Page::Settings);
        w.wait(0.3);
        let k = Kit::neutral(false);
        assert_eq!(w.rt.state.prose(&k).family, rune::Family::Named("IBM Plex Sans"));
        for (dx, font) in [(42.0, ProseFont::OpenMono), (-42.0, ProseFont::IbmPlexSans)] {
            let (x, y) = w.at("prose-font");
            w.rt.pointer_down(x + dx, y);
            w.rt.pointer_up(x + dx, y);
            w.wait(0.3);
            assert!(w.rt.find("prose-sample").is_some());
            assert_eq!(w.rt.state.snap.config.prose_font, font);
            assert!(w.cmds.try_iter().any(|cmd| matches!(cmd, Cmd::SaveConfig(c) if c.prose_font == font)));
            let body = w.rt.state.prose(&k);
            assert_eq!(body.family == k.ty.body.family, font == ProseFont::OpenMono);
            assert_eq!(w.rt.state.prose_editor(&k).metrics.text_area.unwrap().style.family, body.family);
        }
    }

    #[test]
    fn narrow_desktop_returns_to_the_list_and_keeps_the_paper_on_resize() {
        let mut w = Window::new((900.0, 560.0));
        w.rt.update(|s, _| {
            s.snap.papers[1].summary = Some(papyrus_core::Summary { tldr: "A long reading. ".repeat(600), ..Default::default() });
        });
        w.press("paper-2");
        assert!(w.rt.find("list-pane").is_none());
        w.rt.update(|_, tx| tx.scroll_to("detail-scroll", 0.0, 340.0));
        w.wait(0.3);
        for size in [(1150.0, 680.0), (1440.0, 900.0), (900.0, 560.0)] {
            w.rt.set_viewport(size, 2.0);
            w.wait(0.6);
            assert_eq!(w.rt.find("list-pane").is_some(), size.0 >= 960.0);
            assert_eq!(w.rt.state.sidebar.is_open(), size.0 >= 1300.0);
            assert_eq!(w.rt.state.selected, Some(2));
            assert!(w.at("paper-title").1 < 0.0, "resize lost the reading position");
        }
        let y = w.at("paper-title").1;
        w.press("back-to-list");
        assert!(w.rt.find("detail-scroll").is_none());
        w.press("paper-2");
        assert!((w.at("paper-title").1 - y).abs() < 1.0, "title moved from {y} to {}", w.at("paper-title").1);
    }

    #[test]
    fn evidence_and_literal_quotes_stay_with_their_finding() {
        use papyrus_core::{Summary, model::Finding};
        for size in [(1100.0, 780.0), (393.0, 852.0)] {
            let mut w = Window::new(size);
            w.rt.update(|s, _| {
                s.snap.papers[0].summary = Some(Summary {
                    key_findings: vec![
                        Finding {
                            finding: "Precision improved.".into(),
                            evidence: "Larger sample [p. 2].".into(),
                            excerpt: "Values of x_1 and x_2 increased.".into(),
                        },
                        Finding { finding: "Variability fell.".into(), ..Default::default() },
                    ],
                    ..Default::default()
                });
                s.open_paper(1);
            });
            w.wait(0.6);
            let evidence = w.at("evidence-0").1;
            let quote = w.at("excerpt-0").1;
            assert!(evidence < quote && quote < w.at("finding-1").1);
            assert!(w.rt.find("evidence-1").is_none());
            assert!(w.rt.find("excerpt-1").is_none());
            assert!(w.rt.find("tldr").is_none());
        }
    }

    #[test]
    fn back_restores_the_scrolled_library() {
        let mut w = Window::new((900.0, 560.0));
        w.rt.update(|s, _| {
            s.snap.papers.extend((5..=100).map(|id| Paper { id, key: format!("p{id}"), ..Default::default() }));
            s.snap.indexes = Default::default();
        });
        w.wait(0.2);
        w.rt.update(|_, tx| tx.scroll_to("paper-list", 0.0, 20.0 * (ENTRY_HEIGHT + 2.0)));
        w.wait(0.3);
        let y = w.at("paper-22").1;
        w.press("paper-22");
        w.press("back-to-list");
        assert!((w.at("paper-22").1 - y).abs() < 1.0);
    }

    #[test]
    fn phone_sections_menu_reaches_every_secondary_tab() {
        use crate::state::Tab;
        let mut w = Window::new((393.0, 852.0));
        w.rt.update(|s, _| {
            s.snap.papers[0].summary = Some(Default::default());
            s.open_paper(1);
        });
        w.wait(0.6);
        for (i, tab) in [Tab::Methods, Tab::Results, Tab::Figures, Tab::Connections].into_iter().enumerate() {
            w.press("sections-btn");
            w.press(&format!("sections-item{i}"));
            assert_eq!(w.rt.state.tab, tab);
            assert!(!w.rt.state.sections_open);
        }
        for tab in [Tab::Pdf, Tab::Notes, Tab::Overview] {
            w.press(&format!("tab-{}", tab.index()));
            assert_eq!(w.rt.state.tab, tab);
        }
    }

    #[test]
    fn scrolling_a_large_library_mounts_the_right_rows() {
        let mut w = Window::new((1200.0, 800.0));
        w.rt.update(|s, _| {
            s.snap.papers.extend((5..=10_000).map(|id| Paper {
                id, key: format!("p{id}"), title: format!("Estimating variability in sequencing study {id}"),
                authors: vec!["Jane Doe".into(), "Sam Lee".into()], status: Status::Ready, ..Paper::default()
            }));
            s.snap.indexes = Default::default();
        });
        w.wait(0.2);
        let mut samples = Vec::new();
        for i in 1..=120 {
            let start = std::time::Instant::now();
            w.rt.update(|_, tx| tx.scroll_to("paper-list", 0.0, (ENTRY_HEIGHT + 2.0) * i as f32));
            w.rt.frame(1.0 / 60.0);
            samples.push(start.elapsed());
        }
        samples.sort_unstable();
        eprintln!("10k list, 120 scripted scroll frames: p50 {:?}, p95 {:?}", samples[59], samples[113]);
        w.wait(0.2);
        assert!(w.rt.find("paper-1").is_none());
        w.press("paper-123");
        assert_eq!(w.rt.state.selected, Some(123));
    }

    #[test]
    fn an_unmounted_paper_can_be_reached_by_key_and_by_palette() {
        let mut w = Window::new((1200.0, 800.0));
        w.rt.update(|s, _| {
            s.snap.papers.extend((5..=1000).map(|id| Paper { id, key: format!("p{id}"), title: format!("Paper {id}"), ..Paper::default() }));
            s.snap.indexes = Default::default();
        });
        w.wait(0.2);
        assert!(w.rt.find("paper-1000").is_none());
        w.rt.update(|s, tx| crate::keys::run(s, crate::keys::Act::Paper(1000), tx));
        w.wait(0.6);
        w.at("paper-1000");
        w.rt.update(crate::keys::open_palette);
        w.wait(0.3);
        let last = crate::keys::palette_items(&w.rt.state, "").items.len() + 999;
        w.rt.update(|_, tx| tx.scroll_into_view_in("palette-list", format!("pal-{last}")));
        w.wait(0.6);
        w.press(&format!("pal-{last}"));
        assert!(!w.rt.state.palette_open);
        assert_eq!(w.rt.state.selected, Some(1000));
    }

    #[test]
    fn a_right_click_removes_that_paper_and_not_the_open_one() {
        let mut w = Window::new((1280.0, 800.0));
        assert_eq!(w.rt.state.selected, Some(1));
        let (x, y) = w.at("paper-3");
        w.rt.secondary_down(x, y);
        w.rt.secondary_up(x, y);
        w.wait(0.5);
        assert_eq!(w.rt.state.row_menu.map(|(id, _)| id), Some(3));
        // Star, Mark as read, Select, a line, Remove.
        w.press("paper-menu-item4");
        assert_eq!(w.rt.state.undo.as_ref().map(|u| u.what.clone()), Some(Undoable::Papers(vec![3])));
        assert!(w.rt.state.row_menu.is_none() && w.rt.state.paper(3).is_none());
        assert_eq!(w.rt.state.selected, Some(1), "the open paper stays open");
        assert!(w.deleted().is_empty(), "not while it can be undone");
        w.wait(crate::undo::SECONDS + 0.5);
        assert_eq!(w.deleted(), [vec![3]]);
    }

    #[test]
    fn a_held_finger_opens_the_menu_and_a_tap_or_a_scroll_does_not() {
        let mut w = Window::new((393.0, 852.0));
        w.finger("paper-2", 0.9, 60.0);
        assert!(w.rt.state.row_menu.is_none() && !w.rt.state.paper_open, "scrolling");
        w.finger("paper-2", 0.9, 0.0);
        assert_eq!(w.rt.state.row_menu.map(|(id, _)| id), Some(2));
        assert!(!w.rt.state.paper_open && w.rt.state.undo.is_none(), "lifting the finger chooses nothing");
        w.finger("paper-menu-item2", 0.0, 0.0);
        assert_eq!((w.rt.state.selecting, w.rt.state.picked.clone()), (true, vec![2]), "Select");
        w.finger("paper-4", 0.0, 0.0);
        w.finger("remove-picked", 0.0, 0.0);
        assert!(!w.rt.state.selecting);
        assert_eq!(w.rt.state.snap.papers.iter().map(|p| p.id).collect::<Vec<_>>(), [1, 3]);
        w.finger("undo-btn", 0.0, 0.0);
        assert!(w.rt.state.undo.is_none());
        w.wait(13.0);
        assert!(w.deleted().is_empty(), "undone");
        w.finger("paper-1", 0.0, 0.0);
        assert!(w.rt.state.paper_open, "a tap opens the paper");
    }

    #[test]
    fn removing_several_goes_on_to_a_paper_that_stays() {
        let mut w = Window::new((1280.0, 800.0));
        let s = &mut w.rt.state;
        s.open_paper(2);
        s.remove_papers(vec![2, 3]);
        assert_eq!(s.selected, Some(4));
        s.undo_removal();
        assert_eq!(s.selected, Some(2));

        // Picking starts from none each time.
        s.set_selecting(true);
        s.toggle_picked(1);
        s.set_selecting(false);
        s.set_selecting(true);
        assert!(s.picked.is_empty());
        s.remove_picked();
        assert!(s.undo.is_none() && s.selecting);
    }

    #[test]
    fn a_dropped_pdf_shows_until_the_home_base_has_it() {
        let mut w = Window::new((1200.0, 800.0));
        let (tx, rx) = channel();
        w.rt.update(|s, _| {
            s.snap.config.home_base = "homebase".into();
            s.worker.as_mut().unwrap().rx = rx;
            s.filter = Filter::Starred;
        });
        w.rt.drop_files(vec!["/tmp/big.pdf".into()], Some((600.0, 400.0)));
        w.wait(0.1);
        assert!(w.cmds.try_iter().any(|c| matches!(c, Cmd::Add(v) if v == ["/tmp/big.pdf"])));
        tx.send(crate::worker::Ev::SentHome(1, vec!["big.pdf".into()])).unwrap();
        w.wait(0.5);
        w.at("adding-0");
        // Sending takes longer than the person waits: it is said, and nothing is opened over them.
        w.wait(30.0);
        w.at("adding-0");
        let before = w.rt.state.selected;
        tx.send(crate::worker::Ev::Synced(papyrus_core::homebase::SyncReport { added: vec![("big.pdf".into(), Some(4), false)], ..Default::default() })).unwrap();
        tx.send(crate::worker::Ev::Home(Default::default())).unwrap();
        w.wait(0.5);
        assert!(w.rt.find("adding-0").is_none());
        assert!(w.rt.state.toast.as_ref().is_some_and(|(m, _)| m.starts_with("Added")));
        assert_eq!(w.rt.state.selected, before);
    }

    #[test]
    fn a_preprint_and_its_article_are_told_of() {
        let mut w = Window::new((1200.0, 800.0));
        w.rt.update(|s, _| {
            for (i, doi) in [(0, "10.1101/002832"), (1, "10.1186/s13059-014-0550-8")] {
                let p = &mut s.snap.papers[i];
                (p.title, p.authors, p.doi) = (["Moderated estimation of fold change", "Moderated Estimation of Fold-Change."][i].into(), vec!["Michael Love".into()], Some(doi.into()));
            }
            s.snap.indexes = Default::default();
            s.select(3);
        });
        w.wait(0.5);
        assert!(w.rt.find("twin").is_none(), "papers of their own");
        w.rt.update(|s, _| s.select(1));
        w.wait(0.5);
        w.press("twin-open");
        assert_eq!(w.rt.state.selected, Some(2));
        w.press("twin-remove");
        assert!(matches!(&w.rt.state.undo, Some(p) if matches!(&p.what, Undoable::Papers(ids) if ids == &[2])));
        assert!(w.rt.find("twin").is_none());
    }
}
