//! The window: sidebar, then the library (list + detail) or a page, and a status bar.

pub mod detail;
pub mod list;
pub mod pages;
pub mod lightbox;
pub mod palette;
pub mod preview;
pub mod sidebar;

use crate::state::{App, Page};
use crate::theme::{self, g, icon, style};
use crate::worker::Cmd;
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
            .child(icon(g::TRASH, 10.0, c.text_muted, k))
            .child(text(p.label.clone()).font(k.ty.small).color(c.text_base).truncate().shrink())
            .child(
                row()
                    .gap(6.0)
                    .items_center()
                    .px(6.0)
                    .radius(4.0)
                    .hover_fill(c.layer_02)
                    .child(text("Undo").font(k.ty.small_medium).color(c.text_accent))
                    .child(palette::kbd("⌘Z", k))
                    .role("button")
                    .on_press(|s: &mut App| s.undo_removal())
                    .key("undo-btn"),
            );
    } else if let Some((msg, error)) = &s.toast {
        let color = if *error { c.danger.icon } else { c.success.icon };
        left = left.child(icon(if *error { g::WARN } else { g::CHECK }, 10.0, color, k)).child(text(msg.clone()).font(k.ty.small).color(c.text_base).truncate().shrink());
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
        let (glyph, line) = if q.paused && q.running.is_none() { (g::PAUSE, format!("Reading queue paused: {waiting} waiting")) } else { (g::SPIN, format!("{} — {msg}{more}", p.display_title())) };
        // Click to see and arrange the queue.
        left = left
            .child(icon(glyph, 10.0, c.text_accent, k))
            .child(text(line).font(k.ty.small).color(c.text_muted).truncate().shrink())
            .hover_fill(c.layer_01)
            .radius(4.0)
            .px(4.0)
            .on_press(|s: &mut App| s.page = crate::state::Page::Queue);
    } else {
        let ready = s.snap.papers.iter().filter(|p| p.status == Status::Ready).count();
        let links: usize = s.snap.links.values().map(Vec::len).sum::<usize>() / 2;
        left = left.child(text(library_line(s.snap.papers.len(), ready, links)).font(k.ty.small).color(c.text_faint));
    }
    row()
        .key("status-bar")
        .w_full()
        .h(26.0)
        .px(14.0)
        .items_center()
        .gap(10.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], c.border_weak)
        .fill(c.bg_base)
        .child(left)
        .child(list::el_spacer())
        .child(palette::hint(s, k))
        .children(s.on_home_base().then(|| home_base(s, k)))
        .child(text(format!("{} {}", g::BOOK, s.root.display())).font(k.ty.small).color(c.text_faint).truncate_head().max_w(300.0))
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
        .radius(4.0)
        .hover_fill(c.layer_01)
        .role("button")
        .help(help)
        .on_press(|s: &mut App| s.page = Page::Queue)
        .child(icon(glyph, 10.0, if wrong { c.warning.icon } else { c.icon_faint }, k))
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
    let attach = s.selected_paper().is_some_and(|p| matches!(p.status, Status::NeedsPdf | Status::Failed) || p.status == Status::Unread && p.pdf.is_none());
    let msg = if attach { "Drop the PDF to attach it to this paper" } else { "Drop PDFs, a Papyrus export, or a BibTeX or RIS file" };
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
                    .px(36.0)
                    .py(28.0)
                    .gap(10.0)
                    .items_center()
                    .radius(k.radius.xl)
                    .fill(k.c.surface_raised)
                    .border(2.0, k.c.text_accent)
                    .child(text(g::PDF).font(style(k.ty.ui, 32.0, 400.0)).color(k.c.text_accent))
                    .child(text(msg).font(k.ty.ui_medium).color(k.c.text_base)),
            )
            .key("drop-veil"),
    )
}

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let k = theme::kit(cx.system_dark());
    let mut layer: Vec<El> = Vec::new();
    // Reading mode: the open paper alone, no sidebar, list or status bar.
    let reading = s.reading && s.page == Page::Library && s.selected_paper().is_some();
    let main: El = match s.page {
        Page::Library if reading => row().w_full().h_full().min_h(0.0).child(detail::detail(s, &k, &mut layer)),
        Page::Library => row().w_full().h_full().min_h(0.0).child(list::list(s, &k)).child(detail::detail(s, &k, &mut layer)),
        Page::Ask => pages::ask(s, &k),
        Page::Tags => pages::tags(s, &k),
        Page::Settings => pages::settings(s, &k),
        Page::Feed => pages::feed(s, &k, &mut layer),
        Page::Compare => pages::compare(s, &k),
        Page::Queue => pages::queue(s, &k),
    };
    preview::preview(s, &k, &mut layer);
    lightbox::lightbox(s, &k, cx.window_size(), cx.is_reduced_motion(), &mut layer);
    palette::palette(s, &k, &mut layer);
    palette::help(s, &k, &mut layer);
    let title = match s.page {
        Page::Library => s.selected_paper().map(|p| p.display_title().to_owned()).unwrap_or_else(|| "Papyrus".into()),
        Page::Ask => "Ask the library".into(),
        Page::Tags => "Tags".into(),
        Page::Settings => "Settings".into(),
        Page::Feed => "New papers".into(),
        Page::Compare => "Compare".into(),
        Page::Queue => "Reading queue".into(),
    };
    let toolbar = Toolbar::new().title(title);
    let split = SplitView::new(main).toolbar(toolbar).titlebar_inset(cx.titlebar_inset()).reduced_motion(cx.is_reduced_motion());
    let split = if reading {
        split.hide_sidebar_toggle()
    } else {
        split.sidebar(&s.sidebar, |s: &mut App| &mut s.sidebar, sidebar::sidebar(s, &k)).sidebar_padding(14.0, 8.0).sidebar_toggle(SidebarToggle::new().in_header())
    }
    .build(&k);
    let mut root = col().key("root").w_full().h_full().fill(k.c.page).child(col().w_full().grow(1.0).min_h(0.0).child(split));
    // In reading mode the bar shows only to offer Undo.
    if !reading || s.undo.is_some() {
        root = root.child(status_bar(s, &k));
    }
    let mut root = root
        .on_drop_files(|s: &mut App, paths: &[std::path::PathBuf], _: &mut Tx| {
            s.drop_hover = false;
            let target = s.selected_paper().filter(|p| matches!(p.status, Status::NeedsPdf | Status::Failed) || p.status == Status::Unread && p.pdf.is_none()).map(|p| p.id);
            match (target, paths) {
                (Some(id), [one]) if one.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) => s.send(Cmd::AttachPdf(id, one.clone())),
                _ => s.add_files(paths),
            }
        })
        .on_drop_hover(|s: &mut App, on: bool, _: &mut Tx| s.drop_hover = on);
    for o in layer {
        root = root.child(o);
    }
    if let Some(v) = drop_veil(s, &k) {
        root = root.child(v);
    }
    root
}
