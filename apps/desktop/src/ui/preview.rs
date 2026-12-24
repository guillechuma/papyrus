//! Previews on hover: a `[p. N]` reference shows its page, a paper link shows the paper.

use crate::state::App;
use crate::theme::{citation};
use rune::{El, col, row, text};
use rune_kit::{HoverCard, Kit, Placement, Spinner};

/// Seconds the pointer rests on a link before its preview shows.
pub const DELAY: f64 = 0.35;

pub fn preview(s: &App, k: &Kit, layer: &mut Vec<El>) {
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
            .w(392.0)
            .gap(8.0)
            .child(row().gap(8.0).items_center().child(text(format!("Page {n}")).font(k.ty.small_medium).color(c.text_base)).child(text("click to open it").font(k.ty.small).color(c.text_faint)))
            .child(col().w_full().px(6.0).py(6.0).fill(rune::Color::WHITE).radius(k.radius.sm).child(pic))
    } else if let Some(p) = url.strip_prefix("paper:").and_then(|key| s.by_key(key)) {
        let mut card = col()
            .w(380.0)
            .gap(6.0)
            .child(text(p.display_title().to_owned()).font(crate::theme::item(k)).color(c.text_strong).wrap())
            .child(text(citation(p)).font(k.ty.small).color(c.text_muted).truncate());
        if let Some(t) = s.snap.summary(p).map(|s| s.tldr.clone()).filter(|t| !t.is_empty()) {
            card = card.child(text(t).font(s.excerpt(k)).color(c.text_base).wrap().max_lines(6).mt(4.0));
        } else {
            card = card.child(text(p.status.label()).font(k.ty.small).color(c.text_faint));
        }
        card
    } else {
        return;
    };
    HoverCard::new("link-preview").width(420.0).anchor_rect(*rect).placement(Placement::Bottom).gutter(6.0).child(body).open(true).build_overlay(k, layer);
}
