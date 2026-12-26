//! The selected paper: header, tags and collections, then the agent's reading in tabs.

use crate::state::{App, Filter, Tab};
use crate::theme::{Control, action_chip, GLYPH, GLYPH_LARGE, GLYPH_SMALL, glyph, ago, chip, g, gbtn, icon, marker, read_glyph, status_look};
use crate::ui::list::el_spacer;
use crate::ui::reading::{markdown, overview, page_links};
use crate::undo::Undoable;
use crate::worker::Cmd;
use papyrus_core::model::relation_label;
use papyrus_core::{EFFORTS, Harness, Paper, ReadState, Status, note};
use crate::phone::MOBILE;
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, SegmentedControl, Spinner, TextArea, TextInput};

/// Tags and collections on one quiet line: plain words you can click to filter. Removing
/// and adding happen in edit mode, so the line isn't littered with × buttons.
fn filing_row(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let id = p.id;
    let editing = s.tags_editing || s.tag_adding || s.collection_menu;
    // Your mark leads the line; the tags follow it.
    let mut r = row().w_full().gap(10.0).flex_wrap().items_center().key("filing").child(reading_control(p, k).mr(4.0));
    // As many tags as fit beside the mark (about 50 characters), then "+5"; all while editing.
    let mut used = 0;
    let fit = p.tags.iter().take_while(|t| {
        used += t.chars().count() + 2;
        used <= 50
    }).count().max(1);
    let folded = !editing && !s.tags_all && p.tags.len() > fit + 1;
    let shown = if folded { fit } else { p.tags.len() };
    for name in &p.collections {
        let cid = s.snap.collections.iter().find(|x| &x.name == name).map(|x| x.id);
        let mut e = row()
            .gap(6.0)
            .items_center()
            .child(text(g::FOLDER).font(glyph(GLYPH_SMALL, k)).color(c.icon_muted))
            .child(text(name.clone()).font(k.ty.small_medium).color(c.text_base))
            .help("Show this collection")
            .key(format!("colchip-{name}"));
        if let Some(cid) = cid {
            e = e.role("link").keyboard(k).min_h(24.0).touch_target(k).label(name.clone()).on_press(move |s: &mut App| s.set_filter(Filter::Collection(cid)));
        }
        r = r.child(e);
    }
    for t in p.tags.iter().take(shown) {
        let tag = t.clone();
        let mut e = row().gap(4.0).items_center().child(
            row().min_h(24.0).touch_target(k).items_center()
                .child(text(format!("#{t}")).font(k.ty.small).color(c.text_muted))
                .role("link").keyboard(k).label(format!("#{t}"))
                .help("Show papers with this tag")
                .on_press(move |s: &mut App| s.set_filter(Filter::Tag(tag.clone()))),
        );
        if editing {
            let tag2 = t.clone();
            e = e.child(
                gbtn(g::TIMES, &format!("Remove tag {t}"), k)
                    .on_press(move |s: &mut App| s.send(Cmd::RemoveTag(id, tag2.clone()))),
            );
        }
        r = r.child(e.key(format!("tagchip-{t}")));
    }
    if folded {
        let rest = p.tags[shown..].iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ");
        r = r.child(row().min_h(24.0).touch_target(k).center().keyboard(k).child(text(format!("+{}", p.tags.len() - shown)).font(k.ty.small_medium).color(c.text_faint)).px(6.0).radius(k.radius.sm).hover_fill(c.layer_01).role("button").label(format!("+{} more tags", p.tags.len() - shown)).help(rest).on_press(|s: &mut App| s.tags_all = true).key("tags-more"));
    }
    if s.tag_adding {
        r = r.child(
            TextInput::new(&s.tag_edit).label("New tag")
                .placeholder("new tag, then Return")
                .on_edit(|s: &mut App| &mut s.tag_edit)
                .on_submit(move |s: &mut App, tx: &mut Tx| {
                    let t = s.tag_edit.text.trim().to_string();
                    if !t.is_empty() {
                        s.send(Cmd::AddTag(id, t));
                    }
                    s.tag_edit = TextEdit::new("");
                    tx.focus("tag-input", false);
                })
                .on_blur(|s: &mut App, _: &mut Tx| s.tag_adding = false)
                .build(k)
                .key("tag-input")
                .w(170.0),
        );
    }
    if editing {
        if !s.tag_adding {
            r = r.child(link_btn("Add tag", k).on_press(|s: &mut App, tx: &mut Tx| {
                s.tag_adding = true;
                s.tag_edit = TextEdit::new("");
                tx.focus("tag-input", false);
            }).key("add-tag"));
        }
        if !s.collection_menu {
            r = r.child(link_btn("Add collection", k).on_press(|s: &mut App| {
                s.collection_menu = true;
                s.collection_edit = TextEdit::new("");
            }).key("edit-collections"));
        }
        r = r.child(link_btn("Done", k).on_press(|s: &mut App| {
            s.tags_editing = false;
            s.tag_adding = false;
            s.collection_menu = false;
        }).key("filing-done"));
    } else {
        let (label, name) = if !p.tags.is_empty() || !p.collections.is_empty() {
            ("Edit", "Edit tags and collections")
        } else if s.compact.get() {
            ("Tags", "Tags and collections")
        } else {
            ("Add tags or a collection", "Add tags or a collection")
        };
        r = r.child(link_btn(label, k).label(name).on_press(|s: &mut App| s.tags_editing = true).key("edit-filing"));
    }
    r
}

/// A small text button in the muted ink.
fn link_btn(label: &str, k: &Kit) -> El {
    row()
        .min_h(24.0)
        .touch_target(k)
        .px(6.0)
        .radius(k.radius.sm)
        .center()
        .hover_fill(k.c.hover)
        .role("button")
        .keyboard(k)
        .label(label.to_owned())
        .child(text(label.to_owned()).font(k.ty.small).color(k.c.text_muted))
}

/// Collections to put the paper in or take it out of (while editing).
fn collections_picker(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let id = p.id;
    let mut r = row().w_full().gap(6.0).flex_wrap().items_center().px(12.0).py(10.0).radius(k.radius.md).fill(c.layer_01).key("collections-picker");
    r = r.child(text("Collections").font(k.ty.small_medium).color(c.text_muted).mr(4.0));
    for col_ in &s.snap.collections {
        let inside = p.collections.contains(&col_.name);
        let cid = col_.id;
        r = r.child(
            action_chip(if inside { g::CHECK } else { g::PLUS }, &col_.name, if inside { c.text_base } else { c.text_muted }, if inside { c.layer_03 } else { rune::Color::TRANSPARENT }, k)
                .border(1.0, if inside { rune::Color::TRANSPARENT } else { c.border_weak })
                .hover_fill(c.layer_03)
                .role("checkbox").keyboard(k)
                .checked(inside)
                .label(col_.name.clone())
                .on_press(move |s: &mut App| s.send(Cmd::SetInCollection(id, cid, !inside)))
                .key(format!("colpick-{cid}")),
        );
    }
    r.child(
        TextInput::new(&s.collection_edit).label("New collection name")
            .placeholder("New collection")
            .on_edit(|s: &mut App| &mut s.collection_edit)
            .on_submit(move |s: &mut App, _: &mut Tx| {
                let n = s.collection_edit.text.trim().to_string();
                if !n.is_empty() {
                    s.send(Cmd::NewCollection(n, Some(id)));
                }
                s.collection_edit = TextEdit::new("");
            })
            .build(k)
            .key("collection-input")
            .w(170.0),
    )
}

/// To read / Reading / Read as one control; picking the current state again clears it.
fn reading_control(p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let id = p.id;
    let mut r = row().gap(0.0).items_center().radius(k.radius.md).border(1.0, c.border_weak).clip_soft(k.radius.md).key("reading")
        .role("radiogroup").label("Reading status").focus_group().no_focus_follows()
        .focus_group_axis(rune::FocusGroupAxis::Horizontal);
    for (i, st) in ReadState::MARKED.into_iter().enumerate() {
        let on = p.read_state == st;
        let mut seg = row()
            .h(if k.touch_controls() { 44.0 } else { 28.0 })
            .px(if k.touch_controls() { 13.0 } else { 10.0 })
            .gap(6.0)
            .items_center()
            .fill(if on { c.layer_03 } else { rune::Color::TRANSPARENT })
            .hover_fill(if on { c.layer_03 } else { c.hover })
            .role("radio")
            .checked(on)
            .keyboard(k)
            .focus_selected(on)
            .label(st.label())
            .help(if on { "Click again to clear" } else { "Mark it" })
            .on_press(move |s: &mut App| s.send(Cmd::SetReadState(id, if on { ReadState::None } else { st })))
            .child(text(read_glyph(st)).font(glyph(GLYPH_SMALL, k)).color(if on { c.text_accent } else { c.icon_faint }))
            .child(text(st.label()).font(k.ty.small_medium).color(if on { c.text_strong } else { c.text_muted }))
            .key(format!("read-{}", st.as_str()));
        if i > 0 {
            seg = seg.border_sides([0.0, 0.0, 0.0, 1.0], c.border_weak);
        }
        r = r.child(seg);
    }
    r
}

/// The model of a reading, as people call it.
fn read_by(model: &str) -> String {
    if model.is_empty() { "unknown model".into() } else { papyrus_core::agent::model_name(model) }
}

/// Read the paper again, perhaps with another model or effort, and earlier readings.
fn reread_panel(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let mut panel = crate::theme::card(col(), k).key("reread-panel");
    let current = s.snap.summary(p).map(|sm| {
        let effort = if sm.effort.is_empty() { String::new() } else { format!(", {} effort", sm.effort) };
        format!("Current reading: {}{effort}, {}", read_by(&sm.model), ago(sm.generated_at))
    });
    panel = panel
        .child(row().gap(8.0).items_center().child(icon(g::REFRESH, GLYPH, c.text_accent, k)).child(text("Read it again").font(k.ty.ui_medium).color(c.text_base)))
        .child(text(current.unwrap_or_else(|| "Not read yet".into())).font(k.ty.small).color(c.text_muted));
    // Only Claude's models are known here: the others read with the one in Settings.
    let model_pick = match s.reading_harness() {
        Harness::Claude => crate::ui::pages::model_picker(&s.reread_model, "reread-model", k, |s: &mut App, m| s.reread_model = m),
        other => text(format!("{}, {} (set in {})", other.name(), if s.reread_model.is_empty() { "its default model" } else { s.reread_model.as_str() }, if s.on_home_base() { "the home base's settings" } else { "Settings" })).font(k.ty.small).color(c.text_base).key("reread-model"),
    };
    panel = panel
        .child({
            let label = text("Model").font(k.ty.small).color(c.text_muted);
            if s.compact.get() { col().w_full().gap(6.0).child(label).child(model_pick) } else { row().w_full().gap(10.0).items_center().child(label.w(60.0)).child(model_pick) }
        })
        .child(
            {
                let pick = SegmentedControl::new(&crate::ui::pages::effort_names(s), EFFORTS.iter().position(|e| *e == s.reread_effort))
                    .on_pick(|s: &mut App, i, _: &mut Tx| s.reread_effort = EFFORTS[i.min(4)].into());
                let label = text("Thinking").font(k.ty.small).color(c.text_muted);
                // Five levels need a phone's whole width.
                if s.compact.get() {
                    col().w_full().gap(6.0).child(label).child(pick.width(None).build(k).key("reread-effort"))
                } else {
                    row().w_full().gap(10.0).items_center().child(label.w(60.0)).child(pick.fit().build(k).key("reread-effort"))
                }
            },
        );
    let id = p.id;
    panel = panel.child(
        row()
            .w_full()
            .gap(6.0)
            .flex_wrap()
            .child(Button::new("Read again").variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).help("Uses the saved full text; the current reading is kept below").on_press(|s: &mut App| s.reread()).build(k).key("reread-go"))
            .child(
                Button::new("Fetch and read from scratch")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Regular)
                    .help("Looks the paper up and downloads it again, with the usual model")
                    .on_press(move |s: &mut App| {
                        s.send(Cmd::Retry(id));
                        s.reread_open = false;
                    })
                    .build(k)
                    .key("reread-scratch"),
            )
            .child(el_spacer())
            .child(Button::new("Close").variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(|s: &mut App| s.reread_open = false).build(k).key("reread-close")),
    );
    let versions = s.history.get(&p.id).cloned().unwrap_or_default();
    if !versions.is_empty() {
        panel = panel.child(row().gap(6.0).items_center().mt(4.0).child(icon(g::HISTORY, GLYPH_SMALL, c.icon_muted, k)).child(crate::theme::heading("Earlier readings", k)));
        for v in versions {
            let vid = v.id;
            let tldr = v.summary.tldr.clone();
            let effort = if v.summary.effort.is_empty() { String::new() } else { format!(", {} effort", v.summary.effort) };
            panel = panel.child(
                row()
                    .w_full()
                    .gap(10.0)
                    .items_center()
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(2.0)
                            .child(text(format!("{}{effort}, {}", read_by(&v.summary.model), ago(v.created_at))).font(k.ty.small).color(c.text_muted))
                            .child(text(tldr).font(s.excerpt(k)).color(c.text_faint).wrap().max_lines(2)),
                    )
                    .child(Button::new("Restore").variant(ButtonVariant::Outline).control_size(ControlSize::Small).help("Make this the current reading; the current one is kept").on_press(move |s: &mut App| s.send(Cmd::RestoreSummary(vid, id))).build(k).key(format!("restore-{vid}")))
                    .key(format!("version-{vid}")),
            );
        }
    }
    panel
}

/// What you do with a paper: star it, open its PDF, and the rest in one menu.
pub fn actions(s: &App, p: &Paper, k: &Kit, layer: &mut Vec<El>) -> El {
    let id = p.id;
    let starred = p.starred;
    let mut r = row().gap(4.0).items_center();
    r = r.child(
        gbtn(if starred { g::STAR } else { g::STAR_O }, if starred { "Unstar" } else { "Star" }, k)
            .on_press(move |s: &mut App| s.send(Cmd::Star(id, !starred)))
            .key("star-btn"),
    );
    let reading = s.reading;
    if !s.compact.get() {
        r = r.child(
            gbtn(if reading { g::COMPRESS } else { g::EXPAND }, if reading { "Leave focus mode (Esc)" } else { "Focus mode: this paper alone, nothing around it (F)" }, k)
                .on_press(move |s: &mut App| s.set_reading(!reading))
                .key("reading-btn"),
        );
    }
    // On a phone they are here, in the bar over the screen. Finding is in the menu: there is no
    // room for all.
    if s.compact.get() && s.pdf_shows() {
        r = pdf_places(s, r, k);
    }
    // Elsewhere it is in the bar over the PDF.
    if s.compact.get() && k.dark && s.tab == Tab::Pdf && p.pdf.is_some() {
        r = r.child(dark_pages_button(s, k));
    }
    let pdf = p.pdf.as_ref().map(|rel| s.root.join(rel));
    if MOBILE && pdf.is_some() {
        r = r.child(gbtn(g::SHARE, "Share the PDF", k).on_press(move |s: &mut App, tx: &mut Tx| s.share_pdf(id, tx)).key("share-pdf"));
    }
    let note_path = s.root.join("notes").join(format!("{}.md", p.key));
    let text_path = s.root.join("text").join(format!("{}.md", p.key));
    let cite = p.key.clone();
    let bib = p.bibtex();
    let mut menu = rune_kit::Menu::new("paper-more")
        .label("Paper actions")
        .trigger(gbtn(g::ELLIPSIS, "More", k).key("more-btn"))
        .open(s.more_open)
        .on_toggle(|s: &mut App| s.more_open = !s.more_open)
        .on_close(|s: &mut App| s.more_open = false)
        .min_width(230.0);
    if !p.status.busy() {
        menu = if s.snap.summary(p).is_some() {
            menu.item(rune_kit::MenuItem::new("Read it again…").description("Another model or thinking level").on_select(|s: &mut App| {
                s.more_open = false;
                s.open_reread();
            }))
        } else {
            menu.item(rune_kit::MenuItem::new("Try again").description("Look it up, fetch and read it").on_select(move |s: &mut App| {
                s.more_open = false;
                s.send(Cmd::Retry(id));
            }))
        };
        menu = menu.separator();
    }
    if s.compact.get() && s.pdf_shows() {
        menu = menu.item(rune_kit::MenuItem::new("Find in the PDF…").on_select_tx(|s: &mut App, tx: &mut Tx| {
            s.more_open = false;
            s.open_pdf_find(tx);
        }));
        menu = menu.item(rune_kit::MenuItem::new(if s.contents_open { "Hide the contents" } else { "Contents and tables" }).on_select(|s: &mut App| {
            s.more_open = false;
            s.contents_open = !s.contents_open;
        }));
    }
    menu = menu
        .item(rune_kit::MenuItem::new("Copy BibTeX").on_select_tx(move |s: &mut App, tx: &mut Tx| {
            s.more_open = false;
            tx.copy(bib.clone());
            s.notify("Copied BibTeX", false);
        }))
        .item(rune_kit::MenuItem::new("Copy note link").description(format!("[[{cite}]]")).on_select_tx(move |s: &mut App, tx: &mut Tx| {
            s.more_open = false;
            tx.copy(format!("[[{cite}]]"));
            s.notify(format!("Copied [[{cite}]]"), false);
        }))
        .item(rune_kit::MenuItem::new("Export this paper…").description("A .papyrus file with its reading and PDF").on_select_tx({
            let key = p.key.clone();
            move |s: &mut App, tx: &mut Tx| {
                s.more_open = false;
                s.export(Some(vec![id]), &key, tx);
            }
        }));
    // A phone's files are inside the app, where no other app opens them.
    if !MOBILE {
        menu = menu.separator().item(rune_kit::MenuItem::new("Open the Markdown note").on_select_tx(move |s: &mut App, tx: &mut Tx| {
            s.more_open = false;
            let _ = tx.open_path(&note_path);
        }));
    }
    if !MOBILE && text_path.exists() {
        menu = menu.item(rune_kit::MenuItem::new("Open the extracted text").on_select_tx(move |s: &mut App, tx: &mut Tx| {
            s.more_open = false;
            let _ = tx.open_path(&text_path);
        }));
    }
    if let Some(pdf) = pdf.filter(|_| !MOBILE) {
        menu = menu.item(rune_kit::MenuItem::new("Open the PDF in another app").on_select_tx(move |s: &mut App, tx: &mut Tx| {
            s.more_open = false;
            let _ = tx.open_path(&pdf);
        }));
    }
    menu = menu.separator().item(rune_kit::MenuItem::new("Remove from library").description("Its PDF, reading and notes; you can undo it").danger(true).on_select(move |s: &mut App| {
        s.more_open = false;
        s.remove_papers(vec![id]);
    }));
    r.child(menu.build(k, layer))
}

/// A title cut to fit a one-line notice.
pub fn short(title: &str) -> String {
    if title.chars().count() <= 48 {
        return title.to_string();
    }
    format!("{}…", title.chars().take(46).collect::<String>().trim_end())
}

/// "europepmc: GET https://…: http status: 500" → ("Europe PMC", "server error 500").
fn short_reason(line: &str) -> (String, String) {
    let (src, rest) = line.split_once(':').unwrap_or(("", line));
    let src = match src.trim() {
        "europepmc" => "Europe PMC",
        "unpaywall" => "Unpaywall",
        "arxiv" => "arXiv",
        "biorxiv" | "medrxiv" | "biorxiv/medrxiv" => "bioRxiv / medRxiv",
        "crossref" => "Crossref",
        "openalex" => "OpenAlex",
        "semantic scholar" => "Semantic Scholar",
        "publisher" => "the publisher",
        other => other,
    }
    .to_string();
    let rest = rest.trim();
    let why = if let Some(code) = rest.rsplit("http status:").next().filter(|_| rest.contains("http status:")).map(str::trim) {
        match code {
            "404" => "not found".to_string(),
            "401" | "403" => format!("access refused ({code})"),
            c if c.starts_with('5') => format!("server error ({c})"),
            c => format!("HTTP {c}"),
        }
    } else {
        rest.rsplit(": ").next().unwrap_or(rest).to_string()
    };
    (src, why)
}

fn state_callout(s: &App, p: &Paper, k: &Kit) -> Option<El> {
    let c = &k.c;
    let id = p.id;
    let choose_pdf = move |label: &str, variant: ButtonVariant| {
        Button::new(format!("{}  {label}", g::PDF))
            .variant(variant)
            .control_size(ControlSize::Regular)
            .on_press(move |_: &mut App, tx: &mut Tx| {
                let opts = rune::FileDialogOptions { title: "Choose the paper's PDF".into(), ..rune::FileDialogOptions::default() }.filter("PDF", &["pdf"]);
                tx.open_file(opts, move |s: &mut App, r, _: &mut Tx| {
                    if let Ok(Some(path)) = r {
                        s.send(Cmd::AttachPdf(id, path));
                    }
                });
            })
            .build(k)
            .key("attach-pdf")
    };
    match p.status {
        Status::Ready => None,
        Status::Unread => {
            let source = if p.pdf.is_some() {
                "Its PDF is here."
            } else if p.doi.is_some() || p.url.is_some() {
                "Papyrus fetches an open-access PDF first."
            } else {
                "It has no PDF yet: choose it."
            };
            let mut buttons = row().w_full().gap(8.0).flex_wrap().items_center().child(
                Button::new(format!("{}  Read with {}", g::BULB, s.reader()))
                    .variant(ButtonVariant::Contrast)
                    .control_size(ControlSize::Regular)
                    .on_press(move |s: &mut App| s.send(Cmd::Read(vec![id])))
                    .build(k)
                    .key("read-now"),
            );
            if p.pdf.is_none() {
                buttons = buttons.child(choose_pdf("Choose the PDF…", ButtonVariant::Outline));
            }
            Some(
                crate::theme::card(col(), k)
                    .child(row().gap(8.0).items_center().child(icon(g::SQUARE_O, GLYPH, c.text_muted, k)).child(text("Not read yet").font(k.ty.ui_medium).color(c.text_strong)))
                    .child(text(format!("Imported with its details only. {} reads it when you ask. {source}", s.reader())).font(k.ty.ui).color(c.text_muted).wrap())
                    .child(buttons)
                    .key("unread"),
            )
        }
        Status::NeedsPdf => {
            let detail = p.status_detail.clone().unwrap_or_default();
            let tried: Vec<(String, String)> = detail.lines().skip(1).filter(|l| !l.trim().is_empty()).map(short_reason).collect();
            let mut buttons = row().w_full().gap(8.0).flex_wrap().items_center().child(choose_pdf("Choose the PDF…", ButtonVariant::Contrast));
            if let Some(doi) = &p.doi {
                if let Some(url) = s.snap.config.through_library(doi) {
                    buttons = buttons.child(
                        Button::new(format!("{}  Through my library", g::BOOK))
                            .variant(ButtonVariant::Outline)
                            .control_size(ControlSize::Regular)
                            .help("Opens the paper through your library's access. Choose the downloaded PDF here.")
                            .on_press(move |_: &mut App, tx: &mut Tx| { let _ = tx.open_url(&url); })
                            .build(k)
                            .key("via-library"),
                    );
                }
                let url = format!("https://doi.org/{doi}");
                buttons = buttons.child(
                    Button::new(format!("{}  Publisher's page", g::EXTERNAL))
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .help("Download it there, through your institution if you need to, then choose it here")
                        .on_press(move |_: &mut App, tx: &mut Tx| { let _ = tx.open_url(&url); })
                        .build(k),
                );
            }
            let mut card = crate::theme::card(col(), k)
                .child(row().gap(8.0).items_center().child(icon(g::PDF, GLYPH, c.warning.icon, k)).child(text("Papyrus needs the PDF").font(k.ty.ui_medium).color(c.text_strong)))
                .child(text(if k.touch_controls() {
                    format!("No open-access copy was found. Download the PDF from the publisher (or through your library), then choose it here or share it to Papyrus: it finds its paper by DOI and {} reads it right away.", s.reader())
                } else {
                    format!("No open-access copy was found. Download the PDF from the publisher (or through your library), then choose it here. {} reads it right away.", s.reader())
                }).font(k.ty.ui).color(c.text_muted).wrap())
                .child(buttons);
            if !tried.is_empty() {
                let line = tried.iter().map(|(src, why)| format!("{src}: {why}")).collect::<Vec<_>>().join("   ");
                card = card.child(text(format!("Looked in {line}")).font(k.ty.small).color(c.text_faint).wrap().selectable(true));
            }
            Some(card.key("needs-pdf"))
        }
        Status::Failed => {
            let detail = p.status_detail.clone().unwrap_or_default();
            Some(
                col()
                    .w_full()
                    .gap(10.0)
                    .px(16.0)
                    .py(16.0)
                    .radius(k.radius.lg)
                    .fill(c.danger.bg)
                    .border(1.0, c.danger.border)
                    .child(row().gap(8.0).items_center().child(icon(g::WARN, GLYPH, c.danger.icon, k)).child(text("Reading stopped before the end").font(k.ty.ui_medium).color(c.text_strong)))
                    .child(text(detail).font(k.ty.small).color(c.text_muted).wrap().max_lines(6).selectable(true))
                    .child(
                        row()
                            .gap(8.0)
                            .child(Button::new(format!("{}  Try again", g::REFRESH)).variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).on_press(move |s: &mut App| s.send(Cmd::Retry(id))).build(k).key("retry-failed"))
                            .children(p.pdf.is_none().then(|| choose_pdf("Choose the PDF…", ButtonVariant::Outline))),
                    )
                    .key("failed"),
            )
        }
        st => {
            let (color, glyph) = status_look(st, k);
            let q = s.queue();
            let place = q.place(id);
            let mut msg = s.progress_line(p);
            if let Some(n) = place.filter(|n| *n > 0) {
                msg = if q.paused {
                    format!("Waiting, {} in line. The queue is paused.", ordinal(n))
                } else if let Some(why) = &q.held {
                    format!("Waiting, {} in line. {why}. It is read by itself once the limit resets.", ordinal(n))
                } else { format!("Waiting, {} in line.", ordinal(n)) };
            }
            let small = |label: String, key: &str, cmd: fn(i64) -> Cmd| Button::new(label).variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(move |s: &mut App| s.send(cmd(id))).build(k).key(key.to_owned());
            let mut actions = row().gap(6.0).items_center();
            if place.is_some_and(|n| n > 1) {
                actions = actions.child(small(format!("{}  Read next", g::ARROW_UP), "read-next", Cmd::ReadNext));
            }
            if place.is_some() {
                let label = if place == Some(0) { "Stop" } else { "Don't read" };
                actions = actions.child(small(format!("{}  {label}", if place == Some(0) { g::STOP } else { g::TIMES }), "stop-reading", Cmd::Stop));
            }
            Some(
                crate::theme::card(row(), k).items_center()
                    .child(if st == Status::Queued { row().w(16.0) } else { Spinner::new().build(k) })
                    .child(icon(glyph, GLYPH, color, k))
                    .child(col().gap(2.0).shrink().grow(1.0).child(text(st.label()).font(k.ty.ui_medium).color(c.text_base)).child(text(msg).font(k.ty.small).color(c.text_muted).wrap()))
                    .child(actions)
                    .key("progress-card"),
            )
        }
    }
}

/// 2 → "2nd".
pub fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// "methods / resource" → "Methods / resource".
fn sentence(s: &str) -> String {
    let mut c = s.trim().chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// A line that says so, to open the other or remove this one.
fn twin_row(s: &App, p: &Paper, k: &Kit) -> Option<El> {
    let other = s.snap.twin(p)?;
    let preprint = |p: &Paper| p.doi.as_deref().is_some_and(papyrus_core::fetch::is_preprint);
    let what = match (preprint(p), preprint(other)) {
        (true, false) if other.doi.is_some() => "This is a preprint. You also have the published version.",
        (false, true) if p.doi.is_some() => "You also have the preprint of this paper.",
        _ => "This paper is in your library twice.",
    };
    let (id, key) = (p.id, other.key.clone());
    let button = |label: &str| Button::new(label.to_string()).variant(ButtonVariant::Outline).control_size(ControlSize::Small);
    Some(
        row()
            .key("twin")
            .w_full()
            .gap(8.0)
            .flex_wrap()
            .items_center()
            .child(text(what).font(k.ty.ui).color(k.c.text_muted).wrap().shrink())
            .child(button("Open the other").on_press(move |s: &mut App| s.open_key(&key)).build(k).key("twin-open"))
            .child(button("Remove this one").on_press(move |s: &mut App| s.remove_papers(vec![id])).build(k).key("twin-remove")),
    )
}

fn header(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    // What kind of paper, and in what field: the reader's first orientation.
    let summary = s.snap.summary(p);
    let has_kicker = p.status != Status::Ready || summary.is_some_and(|sm| !sm.paper_type.is_empty() || !sm.field.is_empty());
    let mut kicker = row().w_full().gap(8.0).items_center();
    if p.status != Status::Ready {
        let (color, glyph) = status_look(p.status, k);
        kicker = kicker.child(chip(&format!("{glyph} {}", p.status.label()), color, c.layer_01, k));
    }
    if let Some(sm) = summary {
        if !sm.paper_type.is_empty() {
            kicker = kicker.child(text(sentence(&sm.paper_type)).font(k.ty.small_medium).color(c.text_accent));
        }
        if !sm.field.is_empty() {
            kicker = kicker.child(text(sm.field.clone()).font(k.ty.small).color(c.text_faint).truncate().shrink());
        }
    }
    let compact = s.compact.get();
    let title_font = if s.detail_width() < 740.0 && !compact {
        crate::theme::style(k.ty.body_medium, k.text_size(19.0), 660.0)
    } else {
        crate::theme::title(k)
    };
    let title = text(p.display_title().to_owned()).font(title_font).color(c.text_strong).wrap().selectable(true).key("paper-title");
    let mut byline = col().w_full().gap(4.0);
    if !p.authors.is_empty() {
        byline = byline.child(text(p.authors.join(", ")).font(k.ty.ui).color(c.text_muted).wrap().max_lines(2).selectable(true));
    }
    let mut source = String::new();
    if let Some(v) = &p.venue {
        source.push_str(v);
    }
    if let Some(y) = p.year {
        source.push_str(&if source.is_empty() { y.to_string() } else { format!(", {y}") });
    }
    let mut meta_row = row().w_full().gap(if compact { 8.0 } else { 12.0 }).items_center().flex_wrap();
    if !source.is_empty() {
        meta_row = meta_row.child(text(source).font(k.ty.small).color(c.text_muted).truncate().shrink());
    }
    if let Some(doi) = &p.doi {
        meta_row = meta_row.child(text(format!("doi:{doi}")).font(k.ty.small).color(c.text_accent).href(format!("https://doi.org/{doi}")).help("Open the publisher's page").truncate().shrink());
    }
    meta_row = meta_row.child(text(format!("added {}", ago(p.added_at))).font(k.ty.small).color(c.text_faint));
    byline = byline.child(meta_row);
    let code = summary.map(papyrus_core::sources::code).unwrap_or_default();
    if !code.is_empty() {
        let mut r = row().w_full().gap(14.0).flex_wrap().items_center().key("code");
        for x in code {
            let glyph = if x.label.ends_with(" on GitHub") { g::GITHUB } else { g::CODE };
            r = r.child(
                row()
                    .gap(6.0)
                    .items_center()
                    .min_w(0.0)
                    .shrink()
                    .child(icon(glyph, GLYPH_SMALL, c.icon_muted, k))
                    .child(text(x.label).font(k.ty.small).color(c.text_accent).href(x.url).help("Open the paper's code").truncate().shrink()),
            );
        }
        byline = byline.child(r);
    }
    let mut out = col()
        .w_full()
        .gap(12.0)
        .child(col().w_full().gap(8.0).children(has_kicker.then_some(kicker)).child(title).child(byline))
        .child(filing_row(s, p, k));
    if s.collection_menu {
        out = out.child(collections_picker(s, p, k));
    }
    if s.reread_open && !p.status.busy() {
        out = out.child(reread_panel(s, p, k));
    }
    out = out.children(twin_row(s, p, k));
    if let Some(callout) = state_callout(s, p, k) {
        out = out.child(callout);
    }
    if let Some(sm) = summary.filter(|sm| !sm.tldr.trim().is_empty()) {
        // The gist, set off like a pull quote: the highlighter's colour as a rule, not a slab.
        let ink = if k.c.page.luminance() < 0.3 { rune::hex("#e9d64f").unwrap().alpha(0.75) } else { rune::hex("#d4b62a").unwrap() };
        out = out.child(
            col()
                .w_full()
                .mt(4.0)
                .pl(if compact { 12.0 } else { 16.0 })
                .py(4.0)
                .border_sides([0.0, 0.0, 0.0, 3.0], ink)
                .child(text(sm.tldr.clone()).font(s.lead(k)).color(c.text_strong).wrap().selectable(true))
                .key("tldr"),
        );
    }
    out
}

/// Reserve space for paper actions and PDF highlighting before choosing a tab layout.
fn tight(s: &App, k: &Kit) -> bool {
    s.compact.get() || s.detail_width() < if k.touch_controls() { 820.0 } else if s.paper_alone() { 720.0 } else { 680.0 }
}

fn tabs(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    const PRIMARY: [Tab; 3] = [Tab::Overview, Tab::Pdf, Tab::Notes];
    let condensed = tight(s, k) || s.sections_open;
    let visible = if condensed { &PRIMARY[..] } else { &Tab::ALL[..] };
    let touch = k.touch_controls();
    let cell = |label: &str, on: bool| {
        row()
            .h(if touch { 44.0 } else { BAR_HEIGHT })
            .px(if touch && s.width.get() >= 360.0 { 12.0 } else { 8.0 })
            .min_w(if touch { 44.0 } else { 0.0 })
            .center()
            .border_sides([0.0, 0.0, 2.0, 0.0], if on { k.c.text_accent } else { rune::Color::TRANSPARENT })
            .child(text(label.to_owned()).font(k.ty.ui_medium).color(if on { k.c.text_strong } else { k.c.text_muted }))
    };
    let mut r = row().key("tabs").min_w(0.0).grow(1.0).items_center()
        .role("tablist").label("Paper sections").focus_group().no_focus_follows()
        .focus_group_axis(rune::FocusGroupAxis::Horizontal);
    if s.compact.get() {
        r = r.justify_between().px(6.0);
    }
    for &tab in visible {
        let i = tab.index();
        let label = Tab::LABELS[i];
        let on = tab == s.tab;
        r = r.child(cell(label, on).role("tab").keyboard(k).focus_selected(on).a11y_selected(on).label(label)
            .on_press(move |s: &mut App| s.show_tab(tab)).key(format!("tab-{i}")));
    }
    if condensed {
        // Name the active secondary section so readers know where they are.
        let active = !PRIMARY.contains(&s.tab);
        let label = if active { Tab::LABELS[s.tab.index()] } else { "More" };
        let trigger = cell(&format!("{label} ▾"), active).focus_selected(active).key("sections-btn");
        let mut menu = rune_kit::Menu::new("sections")
            .label("More paper sections")
            .trigger(trigger)
            .open(s.sections_open)
            .on_toggle(|s: &mut App| s.sections_open = !s.sections_open)
            .on_close(|s: &mut App| s.sections_open = false)
            .min_width(176.0);
        for tab in Tab::ALL.into_iter().filter(|t| !PRIMARY.contains(t)) {
            let item = rune_kit::MenuItem::new(Tab::LABELS[tab.index()])
                .selected(s.tab == tab)
                .on_select(move |s: &mut App| s.show_tab(tab));
            menu = menu.item(item);
        }
        r = r.child(menu.build(k, layer));
    }
    r
}

fn connections(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let mut out = col().w_full().gap(10.0);
    let links = s.snap.links.get(&p.id).cloned().unwrap_or_default();
    out = out.child(crate::theme::heading("Linked papers", k));
    if links.is_empty() {
        out = out.child(text(format!("No links yet. As more papers are read, {} links this one to related work in your library.", s.reader())).font(k.ty.small).color(c.text_muted).wrap());
    }
    for l in &links {
        let key = l.other_key.clone();
        out = out.child(
            crate::theme::card(col(), k).hover_fill(c.layer_02)
                .role("link").keyboard(k).touch_target(k)
                .label(l.other_title.clone())
                .on_press(move |s: &mut App| s.open_key(&key))
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(chip(&relation_label(&l.relation, l.outgoing), c.text_accent, c.layer_02, k))
                        .child(text(l.other_title.clone()).font(k.ty.ui_medium).color(c.text_base).truncate().shrink()),
                )
                .child(text(l.note.clone()).font(k.ty.small).color(c.text_muted).wrap())
                .key(format!("link-{}-{}-{}", l.other_id, l.relation, l.outgoing)),
        );
    }
    // Papers sharing two or more tags.
    let mut shared: Vec<(usize, &Paper)> = s
        .snap
        .papers
        .iter()
        .filter(|o| o.id != p.id && !links.iter().any(|l| l.other_id == o.id))
        .map(|o| (o.tags.iter().filter(|t| p.tags.contains(t)).count(), o))
        .filter(|(n, _)| *n >= 2)
        .collect();
    shared.sort_by(|a, b| b.0.cmp(&a.0));
    if !shared.is_empty() {
        out = out.child(crate::theme::heading("Shares topics with", k).mt(10.0));
        for (n, o) in shared.into_iter().take(10) {
            let key = o.key.clone();
            out = out.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .px(12.0)
                    .py(8.0)
                    .radius(k.radius.md)
                    .hover_fill(c.layer_01)
                    .items_center()
                    .role("link").keyboard(k).touch_target(k).label(o.display_title().to_owned())
                    .on_press(move |s: &mut App| s.open_key(&key))
                    .child(text(o.display_title().to_owned()).font(k.ty.ui).color(c.text_base).truncate().shrink().grow(1.0))
                    .child(text(format!("{n} tags")).font(k.ty.small).color(c.text_faint))
                    .key(format!("shared-{}", o.id)),
            );
        }
    }
    out.child(citations(s, p, k)).child(references(s, p, k))
}

fn paper_link(s: &App, id: i64, k: &Kit) -> Option<El> {
    let o = s.paper(id)?;
    let key = o.key.clone();
    let meta = [o.author_line(), o.year.map(|y| y.to_string()).unwrap_or_default()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
    Some(
        row()
            .w_full()
            .gap(8.0)
            .px(12.0)
            .py(8.0)
            .radius(k.radius.md)
            .hover_fill(k.c.layer_01)
            .items_center()
            .role("link").keyboard(k).touch_target(k).label(o.display_title().to_owned())
            .on_press(move |s: &mut App| s.open_key(&key))
            .child(text(o.display_title().to_owned()).font(k.ty.ui).color(k.c.text_base).truncate().shrink().grow(1.0))
            .child(text(meta).font(k.ty.small).color(k.c.text_faint))
            .key(format!("cite-{id}")),
    )
}

/// Citations between this paper and others in the library.
fn citations(s: &App, p: &Paper, k: &Kit) -> El {
    let cites: Vec<i64> = s.snap.citations.iter().filter(|(a, _)| *a == p.id).map(|(_, b)| *b).collect();
    let cited_by: Vec<i64> = s.snap.citations.iter().filter(|(_, b)| *b == p.id).map(|(a, _)| *a).collect();
    let mut out = col().w_full().gap(4.0).mt(10.0);
    if cites.is_empty() && cited_by.is_empty() {
        return out;
    }
    if !cites.is_empty() {
        out = out.child(crate::theme::heading(format!("Cites in your library ({})", cites.len()), k));
        for id in cites {
            if let Some(e) = paper_link(s, id, k) {
                out = out.child(e);
            }
        }
    }
    if !cited_by.is_empty() {
        out = out.child(crate::theme::heading(format!("Cited by in your library ({})", cited_by.len()), k).mt(6.0));
        for id in cited_by {
            if let Some(e) = paper_link(s, id, k) {
                out = out.child(e);
            }
        }
    }
    out
}

/// The paper's reference list, with one-click adds for those not in the library.
fn references(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let id = p.id;
    let mut head = row().w_full().gap(8.0).items_center().mt(10.0).child(crate::theme::heading("References", k));
    let mut out = col().w_full().gap(6.0);
    match s.refs.get(&p.id) {
        None => {
            out = out.child(row().gap(8.0).items_center().child(Spinner::new().build(k)).child(text("Looking up the reference list…").font(k.ty.small).color(c.text_muted)));
        }
        Some(Err(e)) => {
            out = out.child(text(format!("Couldn't get the reference list: {e}")).font(k.ty.small).color(c.danger.icon).wrap());
        }
        Some(Ok(refs)) if refs.is_empty() => {
            let why = if p.doi.as_deref().is_some_and(|d| d.to_ascii_lowercase().starts_with("10.48550/arxiv.")) {
                "arXiv papers have no reference list in Crossref."
            } else if p.doi.is_none() {
                "This paper has no DOI, so its references can't be looked up."
            } else {
                "Crossref has no reference list for this paper (many publishers don't deposit one)."
            };
            out = out.child(text(why).font(k.ty.small).color(c.text_muted).wrap());
        }
        Some(Ok(refs)) => {
            let inside = refs.iter().filter(|r| r.in_library.is_some()).count();
            head = head.child(text(format!("{}, {inside} in your library", refs.len())).font(k.ty.small).color(c.text_faint));
            let shown = if s.refs_all { refs.len() } else { refs.len().min(25) };
            for (i, r) in refs.iter().take(shown).enumerate() {
                let mut line = row().w_full().gap(10.0).px(4.0).py(4.0).child(text(format!("{}.", i + 1)).font(k.ty.small).color(c.text_faint).w(26.0)).child(
                    text(r.text.clone()).font(k.ty.small).color(if r.in_library.is_some() { c.text_base } else { c.text_muted }).wrap().max_lines(3).selectable(true).shrink().grow(1.0),
                );
                if let Some(other) = r.in_library.and_then(|o| s.paper(o)) {
                    let key = other.key.clone();
                    line = line.child(action_chip(g::CHECK, "In library", c.text_accent, c.layer_02, k).hover_fill(c.layer_03).role("link").keyboard(k).on_press(move |s: &mut App| s.open_key(&key)));
                } else if let Some(doi) = r.doi.clone() {
                    let d2 = doi.clone();
                    line = line
                        .child(gbtn(g::LINK, "Open on doi.org", k).on_press(move |_: &mut App, tx: &mut Tx| { let _ = tx.open_url(&format!("https://doi.org/{d2}")); }))
                        .child(
                            Button::new(format!("{} Add", g::PLUS))
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Small)
                                .help(format!("Add it to the library and have {} read it", s.reader()))
                                .on_press(move |s: &mut App| s.send(Cmd::Add(vec![doi.clone()])))
                                .build(k),
                        );
                }
                out = out.child(line.key(format!("ref-{i}")));
            }
            if refs.len() > shown {
                out = out.child(Button::new(format!("Show all {}", refs.len())).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut App| s.refs_all = true).build(k).key("refs-all").self_start());
            }
        }
    }
    if s.refs.contains_key(&id) {
        head = head.child(el_spacer()).child(
            gbtn(g::REFRESH, "Look up the references again", k)
                .on_press(move |s: &mut App| {
                    s.refs.remove(&id);
                    s.refs_loading.insert(id);
                    s.send(Cmd::LoadRefs(id, true));
                })
                .key("refs-refresh"),
        );
    }
    col().w_full().gap(6.0).child(head).child(out)
}

/// The paper's highlights, each linking back to its page.
fn highlights(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let hs = s.snap.highlights.get(&p.id).cloned().unwrap_or_default();
    let mut out = col().w_full().gap(10.0).child(crate::theme::heading(format!("Highlights ({})", hs.len()), k));
    if hs.is_empty() {
        return out.child(text("Select a passage on the PDF tab and press Highlight (or H) to keep it here, in the note, and in search.").font(k.ty.small).color(c.text_muted).wrap());
    }
    for h in hs {
        let hid = h.id;
        let page = h.page;
        let quote = h.quote.clone();
        let editing = s.editing_highlight.as_ref().filter(|(e, _)| *e == hid);
        let mut card = crate::theme::card(col(), k)
            .child(text(h.quote.clone()).font(s.prose(k)).color(marker(k).1).wrap().selectable(true).px(6.0).py(4.0).radius(k.radius.xs).fill(marker(k).0));
        card = match editing {
            Some((_, edit)) => card.child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(
                        TextInput::new(edit).label("Edit highlight comment")
                            .placeholder("Your comment")
                            .text_style(s.excerpt(k))
                            .on_edit(|s: &mut App| &mut s.editing_highlight.as_mut().expect("editing").1)
                            .on_submit(move |s: &mut App, _: &mut Tx| {
                                if let Some((id, e)) = s.editing_highlight.take() {
                                    s.send(Cmd::SetHighlightComment(id, e.text.clone()));
                                }
                            })
                            .build(k)
                            .key(format!("hl-edit-{hid}"))
                            .grow(1.0)
                            .shrink(),
                    )
                    .child(Button::new("Save").variant(ButtonVariant::Contrast).control_size(ControlSize::Small).on_press(|s: &mut App| {
                        if let Some((id, e)) = s.editing_highlight.take() {
                            s.send(Cmd::SetHighlightComment(id, e.text.clone()));
                        }
                    })
                    .build(k)),
            ),
            None if !h.comment.trim().is_empty() => card.child(text(h.comment.clone()).font(s.prose(k)).color(c.text_muted).wrap().selectable(true)),
            None => card,
        };
        let comment = h.comment.clone();
        card = card.child(
            row()
                .w_full()
                .gap(12.0)
                .items_center()
                .child(text(format!("Page {}", h.page + 1)).font(k.ty.small_medium).color(c.text_accent).role("link").keyboard(k).min_h(24.0).touch_target(k).help("Show it in the PDF").on_press(move |s: &mut App| s.show_highlight(page, &quote)))
                .child(text(ago(h.created_at)).font(k.ty.small).color(c.text_faint))
                .child(el_spacer())
                .child(gbtn(g::PENCIL, "Edit the comment", k).on_press(move |s: &mut App, tx: &mut Tx| {
                    s.editing_highlight = Some((hid, TextEdit::new(comment.clone())));
                    tx.focus(&format!("hl-edit-{hid}"), false);
                }))
                .child(gbtn(g::TRASH, "Delete the highlight", k).on_press(move |s: &mut App| s.remove(Undoable::Highlight(hid), "Deleted a highlight"))),
        );
        out = out.child(card.key(format!("hl-{hid}")));
    }
    out
}

/// The paper's figures, cut from its PDF, with their captions. Clicking one opens its page.
fn figures_tab(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let id = p.id;
    let quiet = |t: &str| text(t.to_owned()).font(k.ty.ui).color(c.text_muted).wrap();
    if p.pdf.is_none() {
        return quiet("The figures appear here once the paper has its PDF.");
    }
    let again = || Button::new(format!("{}  Look again", g::REFRESH)).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(move |s: &mut App| s.refind_figures(id)).build(k).key("figures-again");
    let shown = match s.figures.get(&id) {
        None => return row().gap(10.0).items_center().child(Spinner::new().build(k)).child(quiet("Finding the figures in the PDF…")),
        Some(Err(e)) => return col().gap(8.0).child(quiet(&format!("Couldn't find the figures: {e}"))).child(again()),
        Some(Ok(v)) if v.is_empty() => return col().gap(8.0).child(quiet("No figures found in this PDF.")).child(again()),
        Some(Ok(v)) => v,
    };
    let mut list = col().w_full().gap(32.0);
    for (i, f) in shown.iter().enumerate() {
        let page = f.figure.page as usize;
        let path = f.path.clone();
        let (w, _) = f.pixels.size();
        let head = row()
            .w_full()
            .gap(10.0)
            .items_center()
            .child(text(f.figure.label.clone()).font(k.ty.ui_medium).color(c.text_strong))
            .child(text(format!("p. {page}")).font(k.ty.small).color(c.text_accent).role("link").keyboard(k).min_h(24.0).touch_target(k).help("Open the PDF at this page").on_press(move |s: &mut App| s.show_page(page.saturating_sub(1))))
            .child(el_spacer())
            .child(gbtn(g::ZOOM_IN, "Enlarge it (z)", k).on_press(move |s: &mut App| s.open_figure(i)))
            .children((!MOBILE).then(|| {
                gbtn(g::EXTERNAL, "Open the image in another app", k).on_press(move |_: &mut App, tx: &mut Tx| {
                    let _ = tx.open_path(&path);
                })
            }));
        // Shown at most at its own size (rendered at 200 dpi: half that in points).
        let image = rune::el()
            .w_full()
            .max_w(w as f32 / 2.0)
            .pixels(&f.pixels)
            .radius(k.radius.md)
            .cursor(rune::Cursor::ZoomIn)
            .help("Enlarge it")
            .on_press(move |s: &mut App| s.open_figure(i));
        let caption = f.figure.caption.strip_prefix(&f.figure.label).map(|r| r.trim_start_matches(['.', ':', ' '])).unwrap_or(&f.figure.caption);
        list = list.child(
            col()
                .w_full()
                .gap(10.0)
                .child(head)
                .child(col().w_full().px(10.0).py(10.0).items_center().radius(k.radius.lg).fill(rune::Color::WHITE).child(image))
                .child(text(caption.to_owned()).font(s.prose(k)).color(c.text_muted).wrap().selectable(true))
                .key(format!("figure-{i}")),
        );
    }
    col()
        .w_full()
        .gap(16.0)
        .child(list)
        .child(row().w_full().gap(8.0).items_center().child(text("Cut from the PDF by Papyrus. One missing or cropped badly?".to_owned()).font(k.ty.small).color(c.text_faint).wrap().shrink()).child(again()))
}

impl App {
    /// Show a figure filling the window, fitted.
    pub fn open_figure(&mut self, i: usize) {
        self.figure_open = Some(i);
        self.zoom.reset();
    }
}

fn notes_tab(s: &App, k: &Kit) -> El {
    let hl = s.selected_paper().map(|p| highlights(s, p, k));
    let pending = s.notes_for.and_then(|id| s.notes_sent.get(&id));
    let failed = pending.is_some_and(|edit| edit.failed);
    col()
        .w_full()
        .gap(10.0)
        .children(hl)
        .child(rune::el().w_full().h(1.0).fill(k.c.border_weak).my(6.0))
        .child(crate::theme::heading("My notes", k))
        .child(text("Edit here. Papyrus regenerates the Markdown file and keeps external edits in notes/recovered/.").font(k.ty.small).color(k.c.text_muted).wrap())
        .child(
            TextArea::new(&s.notes)
                .label("My notes")
                .placeholder("Thoughts, how it relates to your work, things to try…")
                .return_inserts_newline(true)
                .auto_grow(10, 40)
                .width(None)
                .on_edit(|s: &mut App| &mut s.notes)
                .on_blur(|s: &mut App, _: &mut Tx| s.save_notes())
                .build(&s.prose_editor(k))
                .key("notes-editor"),
        )
        .children(pending.map(|_| {
            let (msg, color) = if failed { ("Not saved. Retry before closing Papyrus.", k.c.danger.icon) } else { ("Saving…", k.c.text_muted) };
            text(msg).font(k.ty.small).color(color).wrap()
        }))
        .child(Button::new(if failed { "Retry save" } else { "Save notes" }).variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).on_press(App::save_notes)
        .build(k)
        .key("save-notes")
        .self_start())
}

fn body(s: &App, p: &Paper, k: &Kit) -> El {
    let has_pdf = p.pdf.is_some();
    let fallback = || {
        let mut md = String::new();
        if let Some(a) = &p.abstract_ {
            md.push_str(&format!("## Abstract\n\n{a}\n"));
        }
        if md.is_empty() {
            return text(if p.status.busy() { format!("{} is reading. The digest appears here when it's done.", s.reader()) } else { format!("The digest appears here once {} has read the paper.", s.reader()) }).font(k.ty.ui).color(k.c.text_faint).wrap();
        }
        markdown(s, &md, k)
    };
    match (s.tab, s.snap.summary(p)) {
        (Tab::Overview, Some(sm)) => overview(s, sm, has_pdf, k),
        (Tab::Methods, Some(sm)) => markdown(s, &page_links(&note::methods(sm), has_pdf), k),
        (Tab::Results, Some(sm)) => markdown(s, &page_links(&note::results(sm), has_pdf), k),
        (Tab::Connections, _) => connections(s, p, k),
        (Tab::Notes, _) => notes_tab(s, k),
        (Tab::Figures, _) => figures_tab(s, p, k),
        _ => fallback(),
    }
}

fn pdf_pane(s: &App, p: &Paper, k: &Kit) -> El {
    if p.pdf.is_none() {
        return col().grow(1.0).center().gap(8.0).child(text(g::PDF).font(glyph(GLYPH_LARGE, k)).color(k.c.text_faint)).child(text("No PDF for this paper").font(k.ty.ui).color(k.c.text_muted));
    }
    if !s.root.join(p.pdf.as_deref().unwrap_or_default()).is_file() && s.on_home_base() {
        let id = p.id;
        let say = |t: String| text(t).font(k.ty.ui).color(k.c.text_muted).wrap().align(rune::Align::Center);
        let pane = col().w_full().grow(1.0).center().gap(12.0).px(24.0);
        return match s.files_failed.get(&id) {
            None => pane.child(Spinner::new().build(k)).child(say("Getting the PDF from the home base…".into())),
            Some(why) => pane.child(say(format!("The PDF is on the home base, which didn't send it: {why}"))).child(
                Button::new(format!("{}  Try again", g::REFRESH)).variant(ButtonVariant::Outline).control_size(ControlSize::Regular).on_press(move |s: &mut App| s.fetch_files(id)).build(k).key("fetch-again"),
            ),
        };
    }
    let theme = reader_rune_view::PdfViewTheme::for_appearance(k.dark);
    let view = reader_rune_view::view(s, |s: &App| &s.pdf, |s: &mut App| &mut s.pdf).key("pdf-view").theme(&theme).on_event(crate::touch::on_view_event).build().grow(1.0).min_h(0.0);
    crate::touch::fingers(view, "pdf-view", s.compact.get())
}

fn highlight(s: &mut App, tx: &mut Tx) {
    if s.capture_highlight() {
        tx.focus("highlight-note", false);
    }
}

const BAR_HEIGHT: f32 = 42.0;

/// Whether there is anything to tab between.
fn has_tabs(s: &App, p: &Paper) -> bool {
    p.pdf.is_some() || s.snap.summary(p).is_some()
}

/// Whether the pane says what paper this is. The overview does; the other tabs go straight to
/// their matter, unless something in the header is being edited or needs the person.
pub fn shows_header(s: &App, p: &Paper) -> bool {
    s.tab != Tab::Pdf && (s.tab == Tab::Overview || !has_tabs(s, p) || p.status != Status::Ready || s.tags_editing || s.tag_adding || s.collection_menu || s.reread_open)
}

/// The bar over the paper, the same on every tab: the tabs, and what you do with the paper.
fn bar(s: &App, p: &Paper, k: &Kit, layer: &mut Vec<El>) -> El {
    let tight = tight(s, k);
    let mut bar = row().w_full().h(if k.touch_controls() { 44.0 } else { BAR_HEIGHT }).pl(if s.paper_alone() { 8.0 } else { 24.0 }).pr(if tight { 8.0 } else { 16.0 }).gap(if tight { 2.0 } else { 8.0 }).items_center().border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak);
    if s.paper_alone() && !s.reading {
        bar = bar.child(gbtn(g::LEFT, "Back to library (Esc)", k)
            .on_press(App::back_from_paper).key("back-to-list"));
    }
    bar = if has_tabs(s, p) { bar.child(tabs(s, k, layer)) } else { bar.child(el_spacer()) };
    if s.tab == Tab::Pdf && p.pdf.is_some() {
        bar = pdf_places(s, bar, k).child(contents_button(s, k)).child(find_button(s, k)).children(k.dark.then(|| dark_pages_button(s, k)));
        // Lit once a passage is selected.
        let picked = s.pdf.selected_text().is_some_and(|t| !t.trim().is_empty());
        bar = bar.child(gbtn(g::BRUSH, "Highlight the selected passage (H)", k).fill(if picked { crate::theme::selected(k) } else { rune::Color::TRANSPARENT }).on_press(highlight).key("highlight-btn"));
    }
    bar.child(actions(s, p, k, layer))
}

/// Lit while the PDF's pages are dark. Only there while the app is.
fn dark_pages_button(s: &App, k: &Kit) -> El {
    let on = s.snap.config.dark_pages;
    let help = match (on, crate::phone::MOBILE) {
        (true, true) => "Original pages",
        (false, true) => "Dark pages",
        (true, false) => "Original pages (D)",
        (false, false) => "Dark pages (D)",
    };
    gbtn(g::MOON, help, k).fill(if on { crate::theme::selected(k) } else { rune::Color::TRANSPARENT }).on_press(|s: &mut App| s.toggle_dark_pages()).key("dark-pages")
}

/// Back to where you were before following a link or a page reference, and forward again. Only
/// there while there is somewhere to go; a phone has room for back alone.
fn pdf_places(s: &App, bar: El, k: &Kit) -> El {
    let help = |what: &str, keys: &str| if crate::phone::MOBILE { what.to_string() } else { format!("{what} ({})", crate::keys::shown(keys)) };
    bar.children(s.pdf.can_back().then(|| gbtn(g::ARROW_LEFT, &help("Back to where you were in the PDF", "⌘["), k).on_press(|s: &mut App| _ = s.pdf.back()).key("pdf-back")))
        .children((s.pdf.can_forward() && !s.compact.get()).then(|| gbtn(g::ARROW_RIGHT, &help("Forward in the PDF", "⌘]"), k).on_press(|s: &mut App| _ = s.pdf.forward()).key("pdf-forward")))
}

fn contents_button(s: &App, k: &Kit) -> El {
    let on = s.contents_open;
    gbtn(g::BARS, if crate::phone::MOBILE { "Contents and tables" } else { "Contents and tables (I)" }, k)
        .fill(if on { crate::theme::selected(k) } else { rune::Color::TRANSPARENT })
        .on_press(move |s: &mut App| s.contents_open = !on)
        .key("pdf-contents-btn")
}

fn find_button(s: &App, k: &Kit) -> El {
    let on = s.pdf_find.is_some();
    gbtn(g::SEARCH, &format!("Find in the PDF ({})", crate::keys::shown("⌘F")), k)
        .fill(if on { crate::theme::selected(k) } else { rune::Color::TRANSPARENT })
        .on_press(move |s: &mut App, tx: &mut Tx| if on { s.close_pdf_find(tx) } else { s.open_pdf_find(tx) })
        .key("pdf-find-btn")
}

/// The words looked for in the PDF, how many places have them, and the way through those.
fn find_bar(s: &App, field: &rune::TextEdit, k: &Kit) -> El {
    let help = |what: &str, keys: &str| if crate::phone::MOBILE { what.to_string() } else { format!("{what} ({})", crate::keys::shown(keys)) };
    row()
        .w_full()
        .px(if s.compact.get() { 12.0 } else { 20.0 })
        .py(6.0)
        .gap(4.0)
        .items_center()
        .fill(k.c.layer_01)
        .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
        .child(
            TextInput::new(field)
                .label("Find in the PDF")
                .placeholder("Find in the PDF")
                .on_edit(|s: &mut App| s.pdf_find.get_or_insert_with(|| rune::TextEdit::new("")))
                .on_change(|s: &mut App, _: &mut Tx| s.pdf_find_changed())
                .on_submit(|s: &mut App, _: &mut Tx| s.step_pdf_find(true))
                .on_key_preview(|s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx| {
                    match ev.key {
                        rune::Key::Escape => s.close_pdf_find(tx),
                        rune::Key::Enter if ev.mods.shift => s.step_pdf_find(false),
                        _ => return false,
                    }
                    true
                })
                .build(k)
                .key(crate::state::PDF_FIND)
                .grow(1.0)
                .shrink(),
        )
        .child(text(s.pdf_find_says()).font(k.ty.small).color(k.c.text_muted).role("status").px(8.0))
        .child(gbtn(g::UP, &help("Previous", "⌘⇧G"), k).on_press(|s: &mut App| s.step_pdf_find(false)).key("pdf-find-prev"))
        .child(gbtn(g::DOWN, &help("Next", "⌘G"), k).on_press(|s: &mut App| s.step_pdf_find(true)).key("pdf-find-next"))
        .child(gbtn(g::TIMES, &help("Close", "Esc"), k).on_press(|s: &mut App, tx: &mut Tx| s.close_pdf_find(tx)).key("pdf-find-close"))
        .key("pdf-find")
}

/// On a phone, whose actions are in the bar above.
fn phone_bar(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    row().w_full().border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak).child(tabs(s, k, layer))
}

/// On a phone: the tabs, and once a passage is selected, a row to keep it.
fn phone_pdf_bar(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let picked = s.highlight_draft.is_none() && s.pdf.selected_text().is_some_and(|t| !t.trim().is_empty());
    col().w_full().child(phone_bar(s, k, layer)).children(picked.then(|| {
        row().w_full().px(12.0).py(4.0).items_center().fill(k.c.layer_01).child(text("Keep this passage?").font(k.ty.ui).color(k.c.text_muted)).child(el_spacer()).child(
            Button::new(format!("{} Highlight", g::BRUSH)).variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(highlight).build(k).key("highlight-btn"),
        )
    }))
}

pub fn detail(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let Some(p) = s.selected_paper() else {
        return welcome(s, k);
    };
    let compact = s.compact.get();
    if s.tab == Tab::Pdf {
        let bar = if compact { phone_pdf_bar(s, k, layer) } else { bar(s, p, k, layer) };
        let mut pane = col().key("detail").grow(1.0).shrink().h_full().min_h(0.0).child(bar);
        if let Some(d) = s.highlight_draft.as_ref().filter(|d| d.paper == p.id) {
            pane = pane.child(
                col()
                    .w_full()
                    .px(20.0)
                    .py(10.0)
                    .gap(8.0)
                    .fill(k.c.layer_01)
                    .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
                    .child(text(format!("“{}” — p. {}", d.quote, d.page + 1)).font(k.ty.small).color(k.c.text_base).wrap().max_lines(3))
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_center()
                            .child(
                                TextInput::new(&s.highlight_note).label("Comment on highlighted passage")
                                    .placeholder("Add a comment (optional), then Return")
                                    .on_edit(|s: &mut App| &mut s.highlight_note)
                                    .on_submit(|s: &mut App, _: &mut Tx| s.save_highlight())
                                    .build(k)
                                    .key("highlight-note")
                                    .grow(1.0)
                                    .shrink(),
                            )
                            .child(Button::new("Save").variant(ButtonVariant::Contrast).control_size(ControlSize::Small).on_press(|s: &mut App| s.save_highlight()).build(k).key("highlight-save"))
                            .child(Button::new("Cancel").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut App| s.highlight_draft = None).build(k)),
                    )
                    .key("highlight-draft"),
            );
        }
        pane = pane.children(s.pdf_find.as_ref().filter(|_| s.pdf_shows()).map(|f| find_bar(s, f, k)));
        return pane.child(match (s.contents_open && s.pdf_shows(), compact) {
            (false, _) => pdf_pane(s, p, k),
            (true, true) => super::contents::panel(s, k),
            (true, false) => row().w_full().grow(1.0).min_h(0.0).child(super::contents::panel(s, k)).child(pdf_pane(s, p, k).shrink()),
        });
    }
    let content = super::layout::page_column(compact, 724.0)
        .children(shows_header(s, p).then(|| header(s, p, k)));
    // Until Claude has read it, there is nothing to tab between: show the abstract, if any.
    // A paper found by a search shows where the words are.
    let found = if s.hits.as_ref().is_some_and(|h| h.contains_key(&p.id)) { s.search_terms() } else { Vec::new() };
    let content = if has_tabs(s, p) {
        content.child(body(s, p, k).key(format!("body-{}-{:?}", p.id, s.tab)))
    } else if let Some(a) = &p.abstract_ {
        content.child(markdown(s, &format!("## Abstract\n\n{a}\n"), k))
    } else {
        content
    };
    let content = crate::theme::mark(content, &found, k);
    let bar = match compact {
        true => has_tabs(s, p).then(|| phone_bar(s, k, layer)),
        false => Some(bar(s, p, k, layer)),
    };
    col()
        .key("detail")
        .grow(1.0)
        .shrink()
        .h_full()
        .min_h(0.0)
        .children(bar)
        .child(col().key("detail-scroll").w_full().grow(1.0).min_h(0.0).items_center().scroll(ScrollSpec::default())
            .on_mount(App::restore_tab_scroll)
            .on_scroll_offset({
                let at = s.detail_scroll.clone();
                let here = (p.id, s.tab);
                move |p: rune::ScrollPos| at.set((Some(here), p.offset[1]))
            }).child(content))
}


/// What the detail pane shows with no paper open: how to start, or how to pick one.
fn welcome(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let empty = s.snap.papers.is_empty();
    let mut body = col().w_full().max_w(520.0).gap(16.0);
    if let Some(why) = &s.not_opened {
        body = body
            .child(text("Papyrus couldn't open your library").font(crate::theme::title(k)).color(c.text_strong).wrap())
            .child(text(format!("{why}.")).font(k.ty.ui).color(c.text_base).wrap().selectable(true))
            .child(text("Nothing was changed.").font(k.ty.ui).color(c.text_muted));
        return col().key("detail-empty").grow(1.0).h_full().center().px(32.0).child(body);
    }
    if !empty {
        body = body
            .child(text("Pick a paper from the list").font(crate::theme::title(k)).color(c.text_base))
            .child(text(format!("Or press {}K to ask a question across your whole library.", crate::keys::CMD)).font(k.ty.ui).color(c.text_muted).wrap());
        return col().key("detail-empty").grow(1.0).h_full().center().px(32.0).child(body);
    }
    let step = |glyph: &str, title: &str, how: &str| {
        row()
            .w_full()
            .gap(12.0)
            .child(icon(glyph, GLYPH, c.text_accent, k).mt(1.0))
            .child(col().gap(4.0).shrink().child(text(title.to_owned()).font(k.ty.ui_medium).color(c.text_base)).child(text(how.to_owned()).font(k.ty.small).color(c.text_muted).wrap()))
    };
    let (fill, ink) = marker(k);
    body = body
        .child(text("Start your library").font(crate::theme::title(k)).color(c.text_strong))
        .child(text(format!("Give Papyrus a paper and {} reads it for you: the question, how it was done, what was found, how far to trust it. Everything is filed as notes you keep.", s.reader())).font(k.ty.ui).color(c.text_muted).wrap())
        .child(
            col()
                .w_full()
                .gap(12.0)
                .mt(6.0)
                .child(step(g::LINK, "Type a title, or paste a DOI or link", "In the box at the top of the list. Open-access PDFs are fetched for you."))
                .child(step(g::PDF, "Drop PDFs on the window", "Any number at once. Duplicates are recognized."))
                .child(step(g::FOLDER_OPEN, "Or save them to the inbox", "PDFs saved in the inbox folder inside your library are added on their own, then moved in.")),
        )
        .child(
            row()
                .gap(10.0)
                .items_center()
                .mt(8.0)
                .child(text("Try one:").font(k.ty.small).color(c.text_faint))
                .child(
                    text("DESeq2, Love et al. 2014")
                        .font(k.ty.small_medium)
                        .color(ink)
                        .px(6.0)
                        .py(2.0)
                        .radius(k.radius.xs)
                        .fill(fill)
                        .role("button").keyboard(k).min_h(24.0).touch_target(k)
                        .help("Adds 10.1186/s13059-014-0550-8")
                        .on_press(|s: &mut App| {
                            s.add = TextEdit::new("10.1186/s13059-014-0550-8");
                            s.submit_add();
                        })
                        .key("try-sample"),
                ),
        );
    col().key("detail-empty").grow(1.0).h_full().center().px(32.0).child(body)
}
