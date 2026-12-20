//! The selected paper: header, tags and collections, then the agent's reading in tabs.

use crate::state::{App, Filter, Tab};
use crate::theme::{chip, g, gbtn, icon, status_look, style};
use crate::ui::list::el_spacer;
use crate::worker::Cmd;
use papyrus_core::model::relation_label;
use papyrus_core::{Paper, Status, note};
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Callout, ControlSize, Kit, Markdown, SegmentedControl, Spinner, TextArea, TextInput};

/// `[[key]]` → a link the app can follow.
pub fn wikilinks(md: &str, s: &App) -> String {
    let mut out = String::with_capacity(md.len());
    let mut rest = md;
    while let Some(i) = rest.find("[[") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find("]]") {
            Some(j) => {
                let key = after[..j].trim();
                let label = s.by_key(key).map_or(key.to_string(), |p| format!("{} ({})", p.display_title(), key));
                out.push_str(&format!("[{}](paper:{key})", label.replace(['[', ']'], "")));
                rest = &after[j + 2..];
            }
            None => {
                out.push_str("[[");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn on_link(s: &mut App, url: &str, tx: &mut Tx) {
    if let Some(key) = url.strip_prefix("paper:") {
        s.open_key(key);
    } else {
        let _ = tx.open_url(url);
    }
}

pub fn markdown(md: &str, k: &Kit) -> El {
    Markdown::new(md.to_owned()).selectable(true).on_link_tx(on_link).build(k)
}

fn tags_row(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let id = p.id;
    let mut r = row().w_full().gap(6.0).flex_wrap().items_center().child(icon(g::TAGS, 11.0, c.icon_faint, k));
    for t in &p.tags {
        let tag = t.clone();
        let tag2 = t.clone();
        let x = text(g::TIMES)
            .font(style(k.ty.ui, 9.0, 400.0))
            .color(c.text_faint)
            .help("Remove tag")
            .role("button")
            .label(format!("Remove {t}"))
            .on_press(move |s: &mut App| s.send(Cmd::RemoveTag(id, tag2.clone())));
        r = r.child(
            chip(&format!("#{t}"), c.text_base, c.layer_02, k)
                .hover_fill(c.layer_03)
                .help("Show papers with this tag")
                .on_press(move |s: &mut App| s.set_filter(Filter::Tag(tag.clone())))
                .child(x)
                .key(format!("tagchip-{t}")),
        );
    }
    if s.tag_adding {
        r = r.child(
            TextInput::new(&s.tag_edit)
                .placeholder("new tag")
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
                .w(150.0),
        );
    } else {
        r = r.child(
            chip(&format!("{} tag", g::PLUS), c.text_muted, rune::Color::TRANSPARENT, k)
                .border(1.0, c.border_weak)
                .hover_fill(c.layer_01)
                .role("button")
                .label("Add tag")
                .on_press(|s: &mut App, tx: &mut Tx| {
                    s.tag_adding = true;
                    s.tag_edit = TextEdit::new("");
                    tx.focus("tag-input", false);
                })
                .key("add-tag"),
        );
    }
    r
}

fn collections_row(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let id = p.id;
    let mut r = row().w_full().gap(6.0).flex_wrap().items_center().child(icon(g::FOLDER, 11.0, c.icon_faint, k));
    for col_ in &s.snap.collections {
        let inside = p.collections.contains(&col_.name);
        if !inside && !s.collection_menu {
            continue;
        }
        let cid = col_.id;
        let label = if s.collection_menu { format!("{} {}", if inside { g::CHECK } else { g::PLUS }, col_.name) } else { col_.name.clone() };
        r = r.child(
            chip(&label, if inside { c.text_base } else { c.text_muted }, if inside { c.layer_02 } else { rune::Color::TRANSPARENT }, k)
                .border(1.0, if inside { rune::Color::TRANSPARENT } else { c.border_weak })
                .hover_fill(c.layer_03)
                .role("checkbox")
                .checked(inside)
                .label(col_.name.clone())
                .on_press(move |s: &mut App| {
                    if s.collection_menu {
                        s.send(Cmd::SetInCollection(id, cid, !inside));
                    } else {
                        s.set_filter(Filter::Collection(cid));
                    }
                })
                .key(format!("colchip-{cid}")),
        );
    }
    if s.collection_menu {
        r = r.child(
            TextInput::new(&s.collection_edit)
                .placeholder("new collection")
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
        );
        r = r.child(Button::new("Done").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut App| s.collection_menu = false).build(k).key("collections-done"));
    } else {
        let label = if p.collections.is_empty() { format!("{} Add to collection", g::PLUS) } else { format!("{} Edit", g::PENCIL) };
        r = r.child(
            chip(&label, c.text_muted, rune::Color::TRANSPARENT, k)
                .border(1.0, c.border_weak)
                .hover_fill(c.layer_01)
                .role("button")
                .label("Edit collections")
                .on_press(|s: &mut App| {
                    s.collection_menu = true;
                    s.collection_edit = TextEdit::new("");
                })
                .key("edit-collections"),
        );
    }
    r
}

fn actions(s: &App, p: &Paper, k: &Kit) -> El {
    let id = p.id;
    let starred = p.starred;
    let mut r = row().gap(2.0).items_center();
    r = r.child(
        gbtn(if starred { g::STAR } else { g::STAR_O }, if starred { "Unstar" } else { "Star" }, k)
            .on_press(move |s: &mut App| s.send(Cmd::Star(id, !starred)))
            .key("star-btn"),
    );
    if let Some(pdf) = p.pdf.as_ref().map(|rel| s.root.join(rel)) {
        r = r.child(gbtn(g::EXTERNAL, "Open PDF in another app", k).on_press(move |_: &mut App, tx: &mut Tx| { let _ = tx.open_path(&pdf); }).key("open-pdf"));
    }
    let note_path = s.root.join("notes").join(format!("{}.md", p.key));
    r = r.child(gbtn(g::FILE_TEXT, "Open the Markdown note", k).on_press(move |_: &mut App, tx: &mut Tx| { let _ = tx.open_path(&note_path); }).key("open-note"));
    let text_path = s.root.join("text").join(format!("{}.md", p.key));
    if text_path.exists() {
        r = r.child(gbtn(g::ALIGN_LEFT, "Open the extracted full text", k).on_press(move |_: &mut App, tx: &mut Tx| { let _ = tx.open_path(&text_path); }).key("open-text"));
    }
    let cite = p.key.clone();
    r = r.child(
        gbtn(g::COPY, "Copy citation key", k)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                tx.copy(format!("[[{cite}]]"));
                s.notify(format!("Copied [[{cite}]]"), false);
            })
            .key("copy-key"),
    );
    let bib = p.bibtex();
    r = r.child(
        gbtn(g::QUOTE, "Copy BibTeX", k)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                tx.copy(bib.clone());
                s.notify("Copied BibTeX", false);
            })
            .key("copy-bib"),
    );
    if !p.status.busy() {
        r = r.child(gbtn(g::REFRESH, if p.status == Status::Ready { "Read it again" } else { "Retry" }, k).on_press(move |s: &mut App| s.send(Cmd::Retry(id))).key("retry"));
    }
    r.child(gbtn(g::TRASH, "Remove from library", k).on_press(move |s: &mut App| {
        s.send(Cmd::Delete(id));
        s.selected = None;
    })
    .key("delete"))
}

fn state_callout(s: &App, p: &Paper, k: &Kit) -> Option<El> {
    match p.status {
        Status::Ready => None,
        Status::NeedsPdf => {
            let id = p.id;
            let detail = p.status_detail.clone().unwrap_or_default();
            let tried = detail.lines().skip(1).collect::<Vec<_>>().join("\n");
            Some(
                col()
                    .w_full()
                    .gap(8.0)
                    .child(Callout::warning().title("No open-access full text found").description(format!("Drop the PDF anywhere on this window, or choose it, and Claude will read it.{}", if tried.is_empty() { String::new() } else { format!("\n\nTried:\n{tried}") })).build(k))
                    .child(
                        Button::new(format!("{}  Choose PDF…", g::PDF))
                            .variant(ButtonVariant::Contrast)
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
                            .self_start(),
                    ),
            )
        }
        Status::Failed => Some(Callout::danger().title("Couldn't finish this paper").description(p.status_detail.clone().unwrap_or_default()).build(k)),
        st => {
            let (color, glyph) = status_look(st, k);
            let msg = s.progress.get(&p.id).cloned().or(p.status_detail.clone()).unwrap_or_else(|| st.label().into());
            Some(
                row()
                    .w_full()
                    .gap(10.0)
                    .items_center()
                    .px(14.0)
                    .py(12.0)
                    .radius(k.radius.md)
                    .fill(k.c.layer_01)
                    .border(1.0, k.c.border_weak)
                    .child(Spinner::new().build(k))
                    .child(icon(glyph, 12.0, color, k))
                    .child(col().gap(2.0).shrink().child(text(st.label()).font(k.ty.ui_medium).color(k.c.text_base)).child(text(msg).font(k.ty.small).color(k.c.text_muted).wrap()))
                    .key("progress-card"),
            )
        }
    }
}

fn header(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let mut kicker = row().gap(8.0).items_center().shrink().grow(1.0).min_w(0.0);
    let (color, glyph) = status_look(p.status, k);
    kicker = kicker.child(chip(&format!("{glyph} {}", p.status.label()), color, c.layer_01, k));
    if let Some(sm) = &p.summary {
        if !sm.paper_type.is_empty() {
            kicker = kicker.child(text(sm.paper_type.to_uppercase()).font(style(k.ty.small, 10.5, 600.0)).color(c.text_accent));
        }
        if !sm.field.is_empty() {
            kicker = kicker.child(text(sm.field.clone()).font(k.ty.small).color(c.text_muted).truncate().shrink());
        }
    }
    let title = text(p.display_title().to_owned()).font(style(k.ty.body_medium, 21.0, 650.0)).color(c.text_strong).wrap().selectable(true).key("paper-title");
    let mut byline = col().gap(4.0);
    if !p.authors.is_empty() {
        byline = byline.child(text(p.authors.join(", ")).font(k.ty.ui).color(c.text_muted).wrap().max_lines(2));
    }
    let mut meta: Vec<String> = Vec::new();
    if let Some(v) = &p.venue {
        meta.push(v.clone());
    }
    if let Some(y) = p.year {
        meta.push(y.to_string());
    }
    meta.push(format!("added {}", crate::theme::ago(p.added_at)));
    let mut meta_row = row().gap(10.0).items_center().child(text(meta.join(" · ")).font(k.ty.small).color(c.text_faint).truncate().shrink());
    if let Some(doi) = &p.doi {
        meta_row = meta_row.child(text(format!("{} doi:{doi}", g::LINK)).font(k.ty.small).color(c.text_accent).href(format!("https://doi.org/{doi}")).truncate().shrink());
    }
    byline = byline.child(meta_row);
    let mut out = col()
        .w_full()
        .gap(12.0)
        .child(row().w_full().items_center().child(kicker).child(el_spacer()).child(actions(s, p, k)))
        .child(title)
        .child(byline)
        .child(tags_row(s, p, k))
        .child(collections_row(s, p, k));
    if let Some(sm) = &p.summary {
        if !sm.tldr.is_empty() {
            out = out.child(
                row()
                    .w_full()
                    .gap(12.0)
                    .px(16.0)
                    .py(14.0)
                    .radius(k.radius.lg)
                    .fill(c.layer_01)
                    .border_sides([0.0, 0.0, 0.0, 3.0], c.text_accent)
                    .child(icon(g::BULB, 13.0, c.text_accent, k))
                    .child(text(sm.tldr.clone()).font(style(k.ty.body, 14.0, 450.0)).color(c.text_base).wrap().selectable(true).shrink().grow(1.0))
                    .key("tldr"),
            );
        }
    }
    if let Some(callout) = state_callout(s, p, k) {
        out = out.child(callout);
    }
    out
}

fn tabs(s: &App, k: &Kit) -> El {
    SegmentedControl::new(&Tab::LABELS, Some(s.tab.index()))
        .as_tabs()
        .fit()
        .on_pick(|s: &mut App, i, _: &mut Tx| {
            s.save_notes();
            s.tab = Tab::ALL[i.min(Tab::ALL.len() - 1)];
        })
        .build(k)
        .key("tabs")
}

fn connections(s: &App, p: &Paper, k: &Kit) -> El {
    let c = &k.c;
    let mut out = col().w_full().gap(10.0);
    let links = s.snap.links.get(&p.id).cloned().unwrap_or_default();
    out = out.child(text("Linked by Claude").font(k.ty.ui_medium).color(c.text_base));
    if links.is_empty() {
        out = out.child(text("No links yet. As more papers are read, Claude links this one to related work in your library.").font(k.ty.small).color(c.text_muted).wrap());
    }
    for l in &links {
        let key = l.other_key.clone();
        out = out.child(
            col()
                .w_full()
                .gap(4.0)
                .px(14.0)
                .py(12.0)
                .radius(k.radius.md)
                .fill(c.layer_01)
                .hover_fill(c.layer_02)
                .border(1.0, c.border_weak)
                .role("link")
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
        out = out.child(text("Shares topics with").font(k.ty.ui_medium).color(c.text_base).mt(10.0));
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
                    .role("link")
                    .on_press(move |s: &mut App| s.open_key(&key))
                    .child(text(o.display_title().to_owned()).font(k.ty.ui).color(c.text_base).truncate().shrink().grow(1.0))
                    .child(text(format!("{n} tags")).font(k.ty.small).color(c.text_faint))
                    .key(format!("shared-{}", o.id)),
            );
        }
    }
    out
}

fn notes_tab(s: &App, k: &Kit) -> El {
    col()
        .w_full()
        .gap(10.0)
        .child(text("Your notes are saved into the paper's Markdown note under “My notes”.").font(k.ty.small).color(k.c.text_muted).wrap())
        .child(
            TextArea::new(&s.notes)
                .placeholder("Thoughts, how it relates to your work, things to try…")
                .return_inserts_newline(true)
                .auto_grow(10, 40)
                .width(None)
                .on_edit(|s: &mut App| &mut s.notes)
                .on_blur(|s: &mut App, _: &mut Tx| s.save_notes())
                .build(k)
                .key("notes-editor"),
        )
        .child(Button::new("Save notes").variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).on_press(|s: &mut App| {
            s.save_notes();
            s.notify("Notes saved", false);
        })
        .build(k)
        .key("save-notes")
        .self_start())
}

fn body(s: &App, p: &Paper, k: &Kit) -> El {
    let fallback = || {
        let mut md = String::new();
        if let Some(a) = &p.abstract_ {
            md.push_str(&format!("## Abstract\n\n{a}\n"));
        }
        if md.is_empty() {
            md.push_str(if p.status.busy() { "*Claude hasn't read this paper yet.*" } else { "*No summary.*" });
        }
        markdown(&md, k)
    };
    match (s.tab, &p.summary) {
        (Tab::Overview, Some(sm)) => {
            // The TL;DR already heads the page.
            let sm = papyrus_core::Summary { tldr: String::new(), ..sm.clone() };
            markdown(&wikilinks(&note::overview(&sm), s), k)
        }
        (Tab::Methods, Some(sm)) => markdown(&note::methods(sm), k),
        (Tab::Results, Some(sm)) => markdown(&note::results(sm), k),
        (Tab::Connections, _) => connections(s, p, k),
        (Tab::Notes, _) => notes_tab(s, k),
        _ => fallback(),
    }
}

fn pdf_pane(s: &App, p: &Paper, k: &Kit) -> El {
    if p.pdf.is_none() {
        return col().grow(1.0).center().gap(8.0).child(text(g::PDF).font(style(k.ty.ui, 30.0, 400.0)).color(k.c.text_faint)).child(text("No PDF for this paper").font(k.ty.ui).color(k.c.text_muted));
    }
    let theme = reader_rune_view::PdfViewTheme::for_appearance(k.dark);
    reader_rune_view::view(s, |s: &App| &s.pdf, |s: &mut App| &mut s.pdf).key("pdf-view").theme(&theme).build().grow(1.0).min_h(0.0)
}

pub fn detail(s: &App, k: &Kit) -> El {
    let Some(p) = s.selected_paper() else {
        return col()
            .grow(1.0)
            .h_full()
            .center()
            .gap(10.0)
            .child(text(g::SCROLL).font(style(k.ty.ui, 40.0, 400.0)).color(k.c.text_faint))
            .child(text("Papyrus").font(style(k.ty.body_medium, 20.0, 650.0)).color(k.c.text_muted))
            .child(text("Add a paper by DOI, arXiv id, link or PDF, and Claude will read it for you.").font(k.ty.ui).color(k.c.text_faint))
            .key("detail-empty");
    };
    if s.tab == Tab::Pdf {
        let bar = row()
            .w_full()
            .px(20.0)
            .py(10.0)
            .gap(12.0)
            .items_center()
            .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
            .child(tabs(s, k));
        return col().key("detail").grow(1.0).shrink().h_full().min_h(0.0).child(bar).child(pdf_pane(s, p, k));
    }
    let content = col()
        .w_full()
        .max_w(880.0)
        .px(32.0)
        .pt(24.0)
        .pb(48.0)
        .gap(18.0)
        .child(header(s, p, k))
        .child(tabs(s, k))
        .child(body(s, p, k).key(format!("body-{}-{:?}", p.id, s.tab)));
    col()
        .key("detail")
        .grow(1.0)
        .shrink()
        .h_full()
        .min_h(0.0)
        .child(col().key("detail-scroll").w_full().grow(1.0).min_h(0.0).items_center().scroll(ScrollSpec::default()).child(content))
}

