//! A figure filling the window: zoom with ⌘+ ⌘− or a pinch, pan by dragging, ← → step through
//! the paper's figures, Escape closes.

use crate::state::App;
use crate::theme::{Control, g, gbtn};
use rune::{El, Key, KeyEvent, Tx, row, text};
use rune_kit::{Kit, Preview};

pub fn lightbox(s: &App, k: &Kit, window: (f32, f32), reduced_motion: bool, safe_top: f32, layer: &mut Vec<El>) {
    let Some(i) = s.figure_open else { return };
    let Some(Ok(shown)) = s.selected.and_then(|id| s.figures.get(&id)) else { return };
    let Some(f) = shown.get(i) else { return };
    let (w, h) = f.pixels.size();
    let c = &k.c;
    let page = f.figure.page as usize;
    let where_ = row()
        .gap(10.0)
        .items_center()
        .px(12.0)
        .h(32.0)
        .radius(16.0)
        .fill(c.layer_01)
        .child(text(f.figure.label.clone()).font(k.ty.small_medium).color(c.text_strong))
        .child(text(format!("{} of {}", i + 1, shown.len())).font(k.ty.small).color(c.text_muted))
        .child(text("← →").font(k.ty.small).color(c.text_faint).help("Previous or next figure"));
    let open_pdf = row()
        .px(12.0)
        .h(32.0)
        .items_center()
        .radius(16.0)
        .fill(c.layer_01)
        .child(text(format!("p. {page}")).font(k.ty.small).color(c.text_accent))
        .role("link").keyboard(k).touch_target(k).label(format!("p. {page}, open PDF"))
        .cursor(rune::Cursor::Pointer)
        .help("Open the PDF at this page")
        .on_press(move |s: &mut App| {
            s.figure_open = None;
            s.show_page(page.saturating_sub(1));
        });
    let n = shown.len();
    // The preview draws over the app's own dimmed backdrop; a phone's, small as it is, shows
    // the figure alone.
    let compact = s.compact.get();
    layer.push(rune::el().absolute(0.0, 0.0).w_full().h_full().fill(if compact { c.page } else { c.scrim }).key("lightbox-scrim"));
    let image = rune::el().role("image").label(f.figure.label.clone()).pixels(&f.pixels).fill(rune::Color::WHITE).radius(k.radius.sm).key(format!("lightbox-{i}"));
    let preview = Preview::new(|s: &mut App| &mut s.zoom, [w as f32, h as f32], image).label(f.figure.label.clone());
    // Beside the zoom buttons there is no room for the rest on a phone: it goes on top.
    let (preview, above) = if compact {
        let step = |glyph: &str, help: &str, by: usize| {
            gbtn(glyph, help, k).on_press(move |s: &mut App| {
                s.figure_open = Some((i + by) % n);
                s.zoom.reset();
            })
        };
        let bar = row()
            .key("lightbox-bar")
            .absolute(0.0, safe_top)
            .w_full()
            .px(12.0)
            .gap(8.0)
            .items_center()
            .child(step(g::LEFT, "Previous figure", n - 1).key("lightbox-previous"))
            .child(rune::el().grow(1.0))
            .child(text(format!("{}, {} of {n}", f.figure.label, i + 1)).font(k.ty.ui_medium).color(c.text_base))
            .child(open_pdf)
            .child(rune::el().grow(1.0))
            .child(step(g::RIGHT, "Next figure", 1).key("lightbox-next"));
        (preview, Some(bar))
    } else {
        (preview.leading(where_).trailing(open_pdf), None)
    };
    layer.push(
        preview
            .on_close(|s: &mut App, _: &mut Tx| s.figure_open = None)
            .on_key(move |s: &mut App, ev: &KeyEvent, _: &mut Tx| {
                let step = match ev.key {
                    Key::Left => n - 1,
                    Key::Right => 1,
                    _ => return false,
                };
                if let Some(i) = s.figure_open {
                    s.figure_open = Some((i + step) % n);
                    s.zoom.reset();
                }
                true
            })
            .build(&s.zoom, k, [window.0, window.1], reduced_motion),
    );
    layer.extend(above);
}
