//! One screen at a time, for a phone: the list, a page, the paper, with the menu in a sheet. The
//! panes are the desktop's own; this puts them in a sliding stack, clear of the notch and the keyboard.

use crate::phone::{MENU_FRACTION, MOBILE, Screen};
use crate::state::{App, Page};
use crate::theme::{Control, GLYPH, g, icon};
use crate::ui::{detail, list, palette, sidebar};
use crate::worker::Cmd;
use papyrus_core::Status;
use rune::{Cx, El, ScrollSpec, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, NavigationPage, NavigationStack, Sheet, TextInput};
use std::cell::RefCell;

/// What a page's bar says.
fn title(s: &App, page: Page) -> String {
    match page {
        Page::Library => s.filter_title(),
        _ => super::page_title(page).into(),
    }
}

pub fn screens(s: &App, cx: &mut Cx<App>, k: &Kit, layer: &mut Vec<El>) -> El {
    let [_, right, bottom, left] = cx.safe_area();
    let floating = RefCell::new(Vec::new());
    let stack = NavigationStack::new("screens", &s.nav)
        .with_cx(cx)
        .pad_bottom_safe_area(false)
        .page(|screen| match screen {
            Screen::List => {
                let menu = crate::theme::gbtn(g::BARS, "Menu", k).on_press(|s: &mut App| drop(s.menu.open())).key("menu-btn");
                let mut p = NavigationPage::new("list", title(s, Page::Library), list::list(s, k, &mut floating.borrow_mut())).leading(menu);
                if !s.snap.papers.is_empty() {
                    p = p.trailing(
                        crate::theme::gbtn(if s.add_open { g::TIMES } else { g::PLUS }, if s.add_open { "Done adding" } else { "Add papers" }, k)
                            .on_press(|s: &mut App, tx: &mut Tx| {
                                let open = !s.add_open;
                                s.close_find();
                                s.add_open = open;
                                if open {
                                    tx.focus("add-input", false);
                                }
                            })
                            .key("add-toggle"),
                    );
                }
                p
            }
            Screen::Page(page) => {
                // The centered page title shares the bar with a potentially long filter name.
                let back = if s.width.get() < 400.0 { "Back".into() } else { title(s, Page::Library) };
                NavigationPage::new("page", title(s, *page), super::page_view(s, *page, k, &mut floating.borrow_mut())).back_label(back)
            }
            Screen::Paper => {
                let mut p = NavigationPage::new("paper", "", detail::detail(s, k, &mut floating.borrow_mut()));
                if let Some(paper) = s.selected_paper() {
                    p = p.trailing(detail::actions(s, paper, k, &mut floating.borrow_mut()));
                }
                p.back_label(title(s, s.main_page()))
            }
        })
        .bind(|s: &mut App| &mut s.nav)
        .on_pop(|s: &mut App, screen: &Screen, _: &mut Tx| s.leave_screen(*screen))
        .build(k);
    layer.append(&mut floating.borrow_mut());
    // The grabber and the padding around it take the rest of the sheet.
    let height = cx.window_size().1 * MENU_FRACTION - 56.0 - bottom.max(cx.keyboard_inset());
    Sheet::new("menu", &s.menu).label("Menu").close_button(false).bind(|s: &mut App| &mut s.menu).child(menu(s, k).h(height)).build(k, cx, layer);
    // The home indicator's room, or the keyboard's.
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(col().w_full().grow(1.0).min_h(0.0).child(stack))
        .children(strip(s, k).map(|e| e.pl(16.0 + left).pr(16.0 + right)))
        .child(rune::el().w_full().h(bottom.max(cx.keyboard_inset())))
}

fn menu(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let mut out = col().w_full().min_h(0.0).child(col().w_full().grow(1.0).min_h(0.0).child(sidebar::sidebar(s, k)));
    if s.on_home_base() {
        let (glyph, line, wrong) = crate::home::line(&s.home);
        out = out.child(
            row()
                .w_full()
                .h(48.0)
                .px(20.0)
                .gap(10.0)
                .items_center()
                .border_sides([1.0, 0.0, 0.0, 0.0], c.border_weak)
                .press_fill(c.pressed)
                .role("button").keyboard(k)
                .label("Sync now")
                .on_press(|s: &mut App| s.send(Cmd::SyncNow))
                .child(icon(glyph, GLYPH, if wrong { c.warning.icon } else { c.icon_muted }, k))
                .child(text(line).font(k.ty.ui).color(if wrong { c.text_base } else { c.text_muted }).truncate().shrink())
                .child(list::el_spacer())
                .child(text(crate::home::synced(&s.home)).font(k.ty.small).color(c.text_faint))
                .key("sync-now"),
        );
    }
    out
}

/// What the desktop's status bar would say, while there is something to say.
fn strip(s: &App, k: &Kit) -> Option<El> {
    let c = &k.c;
    let line = |glyph: &str, color, words: String| {
        row().w_full().min_h(44.0).py(8.0).gap(8.0).items_center().fill(c.bg_base).border_sides([1.0, 0.0, 0.0, 0.0], c.border_weak).key("strip").child(icon(glyph, GLYPH, color, k)).child(
            text(words).font(k.ty.ui).color(c.text_base).wrap().max_lines(2).shrink().grow(1.0),
        )
    };
    if let Some(p) = &s.undo {
        let undo = Button::new("Undo").variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(|s: &mut App| s.undo_removal()).build(k).key("undo-btn");
        return Some(line(g::TRASH, c.text_muted, p.label.clone()).role("status").child(undo));
    }
    if let Some((msg, error)) = &s.toast {
        return Some(if *error { line(g::WARN, c.danger.icon, msg.clone()).role("alert") } else { line(g::CHECK, c.success.icon, msg.clone()).role("status") });
    }
    // On the queue's own page the rest is said in full.
    if s.main_page() == Page::Queue {
        return None;
    }
    let to_queue = |e: El| e.role("button").keyboard(k).press_fill(c.pressed).on_press(|s: &mut App| s.go(Page::Queue));
    if s.on_home_base() && s.home.error.is_some() {
        let (glyph, words, _) = crate::home::line(&s.home);
        return Some(to_queue(line(glyph, c.warning.icon, words)));
    }
    let q = s.queue();
    let p = s.snap.papers.iter().find(|p| p.status.busy() && p.status != Status::Queued)?;
    let more = if q.waiting.is_empty() { String::new() } else { format!(" (+{} queued)", q.waiting.len()) };
    Some(to_queue(line(g::SPIN, c.text_accent, format!("{}: {}{more}", detail::short(p.display_title()), s.progress_line(p)))))
}

/// A device with no reader of its own, before it has a home base: there is nothing to do until
/// it does.
pub fn needs_home(s: &App) -> bool {
    (MOBILE || s.show_connect) && !s.on_home_base()
}

pub fn connect(s: &App, cx: &mut Cx<App>, k: &Kit) -> El {
    let c = &k.c;
    let [top, right, bottom, left] = cx.safe_area();
    let step = |n: usize, what: &str| {
        row()
            .w_full()
            .gap(12.0)
            .child(text(format!("{n}")).font(k.ty.ui_medium).color(c.text_accent).w(14.0))
            .child(text(what.to_owned()).font(k.ty.ui).color(c.text_muted).wrap().shrink())
    };
    let card = col()
        .w_full()
        .max_w(520.0)
        .gap(16.0)
        .child(text("Connect to your home base").font(crate::theme::title(k)).color(c.text_strong).wrap())
        .child(text("Papyrus reads papers on a computer of yours that is always on. This device keeps a copy of your library and sends it what you add.").font(k.ty.ui).color(c.text_muted).wrap())
        .child(
            col()
                .w_full()
                .gap(10.0)
                .child(step(1, "On that computer, run papyrus-cli serve. It prints its address."))
                .child(step(2, "Turn on Tailscale on this device, signed in to the same network."))
                .child(step(3, "Enter the computer's Tailscale name here.")),
        )
        .child(
            TextInput::new(&s.settings_home).label("Home base address")
                .placeholder("Tailscale name")
                .input_mode(rune::InputMode::Url)
                .autocorrect(false)
                .on_edit(|s: &mut App| &mut s.settings_home)
                .on_submit(|s: &mut App, _: &mut Tx| s.save_home_base())
                .width(None)
                .build(k)
                .key("set-home"),
        )
        .child(
            Button::new("Connect")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Large)
                .disabled(s.settings_home.text.trim().is_empty())
                .on_press(|s: &mut App| s.save_home_base())
                .build(k)
                .key("connect")
                .self_start(),
        );
    col()
        .key("connect-screen")
        .w_full()
        .h_full()
        .min_h(0.0)
        .pt(top)
        .pl(left)
        .pr(right)
        .pb(bottom.max(cx.keyboard_inset()))
        .child(col().key("connect-scroll").w_full().grow(1.0).min_h(0.0).items_center().scroll(ScrollSpec::default()).child(col().w_full().items_center().px(24.0).pt(48.0).pb(32.0).child(card)))
        .children(strip(s, k).map(|e| e.px(16.0)))
}

/// The keyboard hint makes no sense without keys.
pub fn hint(s: &App, k: &Kit) -> Option<El> {
    (!k.touch_controls()).then(|| palette::hint(s, k))
}
