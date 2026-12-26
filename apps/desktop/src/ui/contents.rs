//! The PDF's contents: its sections and tables, to go to, and the tables to copy. Beside the PDF, or
//! in its place on a phone.

use crate::state::App;
use crate::theme::{Control, g, gbtn};
use papyrus_core::contents::{Contents, Section, Table};
use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{Kit, Spinner};

const WIDTH: f32 = 264.0;

pub fn panel(s: &App, k: &Kit) -> El {
    let phone = s.compact.get();
    let head = row()
        .w_full()
        .pl(16.0)
        .pr(8.0)
        .py(6.0)
        .items_center()
        .child(text("Contents").font(k.ty.ui_medium).color(k.c.text_base))
        .child(super::list::el_spacer())
        .child(gbtn(g::TIMES, if crate::phone::MOBILE { "Close" } else { "Close (I)" }, k).on_press(|s: &mut App| s.contents_open = false).key("contents-close"));
    let say = |t: String| text(t).font(k.ty.small).color(k.c.text_muted).wrap().px(16.0).py(8.0);
    let body = match s.contents_of_selected() {
        None => row().w_full().px(16.0).py(8.0).child(Spinner::new().build(k)),
        Some(Err(why)) => say(format!("Couldn't read the PDF's contents: {why}")),
        Some(Ok(c)) if c.sections.is_empty() && c.tables.is_empty() => say("No sections or tables were found in this PDF.".into()),
        Some(Ok(c)) => list(s, c, k),
    };
    let panel = col().h_full().min_h(0.0).fill(k.c.page).child(head).child(col().key("contents-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(body)).key("contents");
    if phone { panel.w_full().grow(1.0) } else { panel.w(WIDTH).border_sides([0.0, 1.0, 0.0, 0.0], k.c.border_weak) }
}

fn list(s: &App, c: &Contents, k: &Kit) -> El {
    let here = c.at(s.pdf.current_page());
    let mut out = col().w_full().px(8.0).pb(16.0).gap(1.0).children(c.sections.iter().enumerate().map(|(i, x)| section(i, x, here == Some(i), k)).collect::<Vec<_>>());
    if !c.tables.is_empty() {
        out = out.child(text("Tables").font(k.ty.ui_medium).color(k.c.text_base).px(8.0).pt(if c.sections.is_empty() { 0.0 } else { 16.0 }).pb(4.0)).children(c.tables.iter().enumerate().map(|(i, t)| table(i, t, k)).collect::<Vec<_>>());
    }
    out
}

fn place(page: usize, top: Option<f32>, label: String, k: &Kit) -> El {
    row()
        .px(8.0)
        .py(if k.touch_controls() { 11.0 } else { 4.0 })
        .gap(8.0)
        .radius(k.radius.sm)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .role("button")
        .keyboard(k)
        .label(label)
        .on_press(move |s: &mut App| s.go_to_place(page, top))
}

fn number(page: usize, k: &Kit) -> El {
    text((page + 1).to_string()).font(k.ty.small).color(k.c.text_faint)
}

fn section(i: usize, x: &Section, here: bool, k: &Kit) -> El {
    let e = place(x.page, x.top, format!("{}, page {}", x.title, x.page + 1), k)
        .w_full()
        .pl(8.0 + 12.0 * x.depth as f32)
        .child(text(x.title.clone()).font(if x.depth == 0 { k.ty.small_medium } else { k.ty.small }).color(if x.depth == 0 || here { k.c.text_base } else { k.c.text_muted }).wrap().max_lines(2).grow(1.0).shrink())
        .child(number(x.page, k))
        .key(format!("section-{i}"));
    if here { e.fill(crate::theme::selected(k)) } else { e }
}

fn table(i: usize, t: &Table, k: &Kit) -> El {
    let words = col()
        .grow(1.0)
        .shrink()
        .child(text(t.label.clone()).font(k.ty.small_medium).color(k.c.text_base))
        .children((t.about() != "").then(|| text(t.about().to_owned()).font(k.ty.small).color(k.c.text_muted).wrap().max_lines(2)));
    row()
        .w_full()
        .items_center()
        .child(place(t.page, Some(t.top), format!("{}, page {}", t.label, t.page + 1), k).grow(1.0).shrink().child(words).child(number(t.page, k)))
        .child(gbtn(g::COPY, &format!("Copy {} as CSV", t.label), k).on_press(move |s: &mut App, tx: &mut Tx| s.copy_table(i, tx)).key(format!("copy-table-{i}")))
        .key(format!("table-{i}"))
}
