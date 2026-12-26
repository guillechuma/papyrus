//! The window: sidebar, then the library (list + detail) or a page, and a status bar.

mod contents;
pub mod detail;
mod layout;
pub mod list;
pub mod pages;
pub mod lightbox;
pub mod palette;
pub mod phone;
pub mod preview;
mod reading;
pub mod sidebar;

use crate::state::{App, Page};
use crate::theme::{Control, GLYPH_LARGE, GLYPH_SMALL, glyph, self, g, icon};
use papyrus_core::Status;
use rune::{Cx, El, Tx, col, row, text};
use rune_kit::Kit;
use rune_kit::shell::{SidebarToggle, SplitView, Toolbar};

fn status_bar(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let busy: Vec<_> = s.snap.papers.iter().filter(|p| p.status.busy()).collect();
    let mut left = row().gap(8.0).items_center().shrink();
    if let Some(p) = &s.undo {
        left = left
            .child(icon(g::TRASH, GLYPH_SMALL, c.text_muted, k))
            .child(text(p.label.clone()).role("status").font(k.ty.small).color(c.text_base).truncate().shrink())
            .child(
                row()
                    .gap(6.0)
                    .items_center()
                    .px(6.0)
                    .radius(k.radius.sm)
                    .hover_fill(c.layer_02)
                    .child(text("Undo").font(k.ty.small_medium).color(c.text_accent))
                    .child(palette::kbd("⌘Z", k))
                    .role("button").keyboard(k).min_h(24.0).label("Undo")
                    .on_press(|s: &mut App| s.undo_removal())
                    .key("undo-btn"),
            );
    } else if let Some((msg, error)) = &s.toast {
        let color = if *error { c.danger.icon } else { c.success.icon };
        left = left.child(icon(if *error { g::WARN } else { g::CHECK }, GLYPH_SMALL, color, k)).child(text(msg.clone()).role(if *error { "alert" } else { "status" }).font(k.ty.small).color(c.text_base).truncate().shrink());
    } else if let Some(p) = busy.iter().find(|p| p.status != Status::Queued).or(busy.first()) {
        let q = s.queue();
        let msg = s.progress_line(p);
        let waiting = q.waiting.len().max(busy.len().saturating_sub(1));
        let more = if q.paused {
            format!("  (queue paused, {waiting} waiting)")
        } else if waiting > 0 {
            format!("  (+{waiting} queued)")
        } else {
            String::new()
        };
        let (glyph, line) = if let Some(why) = q.held.as_ref().filter(|_| q.running.is_none() && !q.paused) {
            (g::PAUSE, format!("{waiting} waiting to be read. {why}"))
        } else if q.paused && q.running.is_none() { (g::PAUSE, format!("Reading queue paused: {waiting} waiting")) } else { (g::SPIN, format!("{} — {msg}{more}", p.display_title())) };
        // Click to see and arrange the queue.
        left = left
            .child(icon(glyph, GLYPH_SMALL, c.text_accent, k))
            .child(text(line).font(k.ty.small).color(c.text_muted).truncate().shrink())
            .hover_fill(c.layer_01)
            .radius(k.radius.sm)
            .px(4.0)
            .role("button").keyboard(k).min_h(24.0).label("Open reading queue")
            .on_press(|s: &mut App| s.go(Page::Queue));
    } else {
        let ready = s.snap.papers.iter().filter(|p| p.status == Status::Ready).count();
        let links: usize = s.snap.links.values().map(Vec::len).sum::<usize>() / 2;
        left = left.child(text(library_line(s.snap.papers.len(), ready, links)).font(k.ty.small).color(c.text_faint));
    }
    row()
        .key("status-bar")
        .w_full()
        .h(26.0)
        .px(12.0)
        .items_center()
        .gap(10.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], c.border_weak)
        .fill(c.bg_base)
        .child(left)
        .child(list::el_spacer())
        .children(phone::hint(s, k))
        .children(s.on_home_base().then(|| home_base(s, k)))
        // A tablet's folder is inside the app: nothing to know.
        .children((!crate::phone::MOBILE).then(|| text(format!("{} {}", g::BOOK, s.root.display())).font(k.ty.small).color(c.text_faint).truncate_head().max_w(300.0)))
}

/// How this copy stands with the home base; the queue page has the details.
fn home_base(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let (glyph, line, wrong) = crate::home::line(&s.home);
    let help = s.home.error.clone().unwrap_or_else(|| crate::home::synced(&s.home));
    row()
        .gap(4.0)
        .items_center()
        .px(4.0)
        .radius(k.radius.sm)
        .hover_fill(c.layer_01)
        .role("button").keyboard(k).min_h(24.0)
        .label(format!("{line}, show home base details"))
        .help(help)
        .on_press(|s: &mut App| s.go(Page::Queue))
        .child(icon(glyph, GLYPH_SMALL, if wrong { c.warning.icon } else { c.icon_faint }, k))
        .child(text(line).font(k.ty.small).color(if wrong { c.text_base } else { c.text_faint }))
        .key("home-base")
}

/// "5 papers, 4 read by Claude, 6 connections".
fn library_line(papers: usize, ready: usize, links: usize) -> String {
    let n = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut parts = vec![n(papers, "paper", "papers")];
    if ready > 0 && ready < papers {
        parts.push(format!("{ready} read"));
    }
    if links > 0 {
        parts.push(n(links, "connection", "connections"));
    }
    parts.join(", ")
}

fn drop_veil(s: &App, k: &Kit) -> Option<El> {
    if !s.drop_hover {
        return None;
    }
    let msg = "Drop PDFs, a Papyrus export, or a BibTeX or RIS file";
    Some(
        col()
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .center()
            .gap(10.0)
            .fill(k.c.scrim)
            .child(
                col()
                    .px(32.0)
                    .py(24.0)
                    .gap(10.0)
                    .items_center()
                    .radius(k.radius.xl)
                    .fill(k.c.surface_raised)
                    .border(2.0, k.c.text_accent)
                    .child(text(g::PDF).font(glyph(GLYPH_LARGE, k)).color(k.c.text_accent))
                    .child(text(msg).font(k.ty.ui_medium).color(k.c.text_base)),
            )
            .key("drop-veil"),
    )
}

/// A full-width page: anything but the library.
fn page_view(s: &App, page: Page, k: &Kit, layer: &mut Vec<El>) -> El {
    match page {
        // The library is a list and a paper; the caller lays them out.
        Page::Library => rune::el(),
        Page::Ask => pages::ask(s, k),
        Page::Tags => pages::tags(s, k),
        Page::Settings => pages::settings(s, k),
        Page::Feed => pages::feed(s, k, layer),
        Page::Compare => pages::compare(s, k),
        Page::Queue => pages::queue(s, k),
    }
}

fn page_title(page: Page) -> &'static str {
    match page {
        Page::Library => "Papyrus",
        Page::Ask => "Ask the library",
        Page::Tags => "Tags",
        Page::Settings => "Settings",
        Page::Feed => "Following",
        Page::Compare => "Compare",
        Page::Queue => "Reading queue",
    }
}

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    cx.press_on_return();
    let window = cx.window_size();
    let compact = crate::phone::compact(window);
    s.compact.set(compact);
    s.width.set(window.0);
    // The PDF's pages follow at the next poll, which has to come.
    if s.dark.replace(cx.system_dark()) != cx.system_dark()
        && let Some(wake) = &s.wake
    {
        wake();
    }
    let k = theme::kit(cx.system_dark(), compact || cx.touch_controls()).with_fill_fields(compact);
    let mut layer: Vec<El> = Vec::new();
    let mut root = if phone::needs_home(s) {
        phone::connect(s, cx, &k)
    } else if compact {
        phone::screens(s, cx, &k, &mut layer)
    } else {
        panes(s, cx, &k, &mut layer)
    }
    .key("root")
    .fill(k.c.page)
    .on_layout(|s: &mut App, [_, _, w, _]: [f32; 4]| s.keep_sidebar(w))
    .on_drop_files(|s: &mut App, paths: &[std::path::PathBuf], _: &mut Tx| {
        s.drop_hover = false;
        s.add_files(paths);
    })
    .on_drop_hover(|s: &mut App, on: bool, _: &mut Tx| s.drop_hover = on);
    if !k.touch_controls() {
        preview::preview(s, &k, &mut layer);
    }
    lightbox::lightbox(s, &k, window, cx.is_reduced_motion(), cx.safe_area()[0], &mut layer);
    palette::palette(s, &k, &mut layer);
    palette::help(s, &k, &mut layer);
    for o in layer {
        root = root.child(o);
    }
    if let Some(v) = drop_veil(s, &k) {
        root = root.child(v);
    }
    root
}

/// The desktop's window, and an iPad's: sidebar, list and paper side by side.
fn panes(s: &App, cx: &mut Cx<App>, k: &Kit, layer: &mut Vec<El>) -> El {
    // Reading mode: the open paper alone, no sidebar, list or status bar.
    let reading = s.reading && s.page == Page::Library && s.selected_paper().is_some();
    let main: El = match s.page {
        Page::Library if reading || s.paper_alone() => row().w_full().h_full().min_h(0.0).child(detail::detail(s, k, layer)),
        Page::Library if s.single_pane() => list::list(s, k, layer),
        Page::Library => row().w_full().h_full().min_h(0.0).child(list::list(s, k, layer)).child(detail::detail(s, k, layer)),
        page => page_view(s, page, k, layer),
    };
    // Pages and a paper's overview say their own title; the bar says a paper's while they don't.
    let toolbar = match s.selected_paper().filter(|p| s.page == Page::Library && (reading || !s.single_pane() || s.paper_alone()) && !detail::shows_header(s, p)) {
        Some(p) => Toolbar::new().title(p.display_title()),
        None => Toolbar::new().label(page_title(s.page)),
    };
    let split = SplitView::new(main).toolbar(toolbar).titlebar_inset(cx.titlebar_inset()).reduced_motion(cx.is_reduced_motion());
    let split = if reading {
        split.hide_sidebar_toggle()
    } else {
        split.sidebar(&s.sidebar, |s: &mut App| &mut s.sidebar, sidebar::sidebar(s, k)).sidebar_padding(14.0, 8.0).sidebar_toggle(SidebarToggle::new().in_header())
    }
    .build(k);
    // Clear of an iPad's status bar, home indicator and keyboard; all zero on a Mac.
    let [top, right, bottom, left] = cx.safe_area();
    let mut root = col().w_full().h_full().pt(top).pr(right).pb(bottom.max(cx.keyboard_inset())).pl(left).child(col().w_full().grow(1.0).min_h(0.0).child(split));
    // In reading mode the bar shows only to offer Undo.
    if !reading || s.undo.is_some() {
        root = root.child(status_bar(s, k));
    }
    root
}
