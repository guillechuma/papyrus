//! Previews on hover: a `[p. N]` reference shows its page, a paper link shows the paper, and a link
//! inside the PDF shows the reference, figure or place it leads to.

use crate::state::App;
use crate::theme::{citation};
use rune::{El, col, row, text};
use rune_kit::{HoverCard, Kit, Placement, Spinner};

/// Seconds the pointer rests on a link before its preview shows.
pub const DELAY: f64 = 0.35;

/// How wide a preview's picture is at most, in points, and how high.
pub const WIDTH: f32 = 392.0;
const HEIGHT: f32 = 300.0;

/// The words over a preview's picture.
fn title(name: String, k: &Kit) -> El {
    row().gap(8.0).items_center().child(text(name).font(k.ty.small_medium).color(k.c.text_base)).child(text("click to open it").font(k.ty.small).color(k.c.text_faint))
}

fn card(at: [f32; 4], body: El, k: &Kit, layer: &mut Vec<El>) {
    HoverCard::new("link-preview").width(420.0).anchor_rect(at).placement(Placement::Bottom).gutter(6.0).child(body).open(true).build_overlay(k, layer);
}

/// Nothing shows until the picture is there, and nothing at all where there is none to show.
fn pdf_link(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(l) = s.pdf_link.as_ref().filter(|l| s.now >= l.since + DELAY) else { return };
    let Some(Some(to)) = s.pdf_links.get(&l.at) else { return };
    let (w, h) = to.pixels.size();
    // Text up to 1.6 times its size on the page: small print is easier to read, not blown up.
    let scale = (WIDTH.min(to.points * 1.6) / w as f32).min(HEIGHT / h as f32);
    let picture = rune::el().w(w as f32 * scale).h(h as f32 * scale).pixels(&to.pixels);
    let page = format!("Page {}", l.link.page + 1);
    let name = to.figure.as_ref().map_or(page.clone(), |f| format!("{f}, {}", page.to_lowercase()));
    let body = col().w_full().gap(8.0).child(title(name, k)).child(col().w_full().py(8.0).items_center().fill(rune::Color::WHITE).radius(k.radius.sm).child(picture));
    card(s.pdf_link_rect(l), body, k, layer);
}

pub fn preview(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if s.pdf_link.is_some() {
        return pdf_link(s, k, layer);
    }
    let Some((url, rect, since)) = &s.link_hover else { return };
    if s.now < since + DELAY {
        return;
    }
    let c = &k.c;
    let body = if let Some(n) = url.strip_prefix("page:").and_then(|n| n.parse::<usize>().ok()) {
        let Some(id) = s.selected else { return };
        let pic = match s.page_previews.get(&(id, n.saturating_sub(1))) {
            Some(Some(px)) => rune::el().w_full().max_w(380.0).pixels(px).radius(k.radius.sm),
            Some(None) => text("Page preview unavailable").font(k.ty.small).color(rune::Color::BLACK),
            None => row().w(380.0).h(120.0).center().child(Spinner::new().build(k)),
        };
        col()
            .w_full()
            .gap(8.0)
            .child(title(format!("Page {n}"), k))
            .child(col().w_full().px(6.0).py(6.0).items_center().fill(rune::Color::WHITE).radius(k.radius.sm).child(pic))
    } else if let Some(p) = url.strip_prefix("paper:").and_then(|key| s.by_key(key)) {
        let mut about = col()
            .w(380.0)
            .gap(6.0)
            .child(text(p.display_title().to_owned()).font(crate::theme::item(k)).color(c.text_strong).wrap())
            .child(text(citation(p)).font(k.ty.small).color(c.text_muted).truncate());
        if let Some(t) = s.snap.summary(p).map(|s| s.tldr.clone()).filter(|t| !t.is_empty()) {
            about = about.child(text(t).font(s.excerpt(k)).color(c.text_base).wrap().max_lines(6).mt(4.0));
        } else {
            about = about.child(text(p.status.label()).font(k.ty.small).color(c.text_faint));
        }
        about
    } else {
        return;
    };
    card(*rect, body, k, layer);
}
