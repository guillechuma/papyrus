//! Full-width pages: ask the library, new papers, a comparison, tags, settings.

use crate::state::{App, Filter, Page};
use crate::theme::{Control, action_chip, GLYPH, GLYPH_SMALL, ago, chip, g, gbtn, icon};
use crate::ui::reading::{markdown, wikilinks, wikilinks_short};
use crate::ui::list::el_spacer;
use crate::worker::Cmd;
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use papyrus_core::agent::{FAMILIES, model_name, model_parts};
use papyrus_core::{EFFORTS, Harness};
use rune_kit::{Button, ButtonVariant, Callout, ControlSize, Kit, SegmentedControl, Spinner, TextArea, TextInput};

fn page(s: &App, title: &str, subtitle: &str, body: El, k: &Kit) -> El {
    // On a phone the bar above says the title.
    let compact = s.compact.get();
    let mut head = col().w_full().gap(8.0);
    if !compact {
        head = head.child(text(title.to_owned()).font(crate::theme::title(k)).color(k.c.text_strong));
    }
    col().grow(1.0).h_full().min_h(0.0).child(
        col().key("page-scroll").w_full().grow(1.0).min_h(0.0).items_center().scroll(ScrollSpec::default()).child(
            super::layout::page_column(compact, 820.0)
                .child(head.child(text(subtitle.to_owned()).font(k.ty.ui).color(k.c.text_muted).wrap()))
                .child(body),
        ),
    )
}

const EXAMPLES: [&str; 4] = [
    "Which methods in my library handle low replicate numbers, and how do they compare?",
    "Summarize what my papers agree and disagree on.",
    "Which datasets are used across these papers?",
    "What open questions come up repeatedly?",
];

pub fn ask(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let ready = s.snap.papers.iter().filter(|p| p.status == papyrus_core::Status::Ready).count();
    let chat = s.chat.as_ref();
    let mut thread = col().w_full().gap(16.0);
    if let Some(chat) = chat {
        for (i, qa) in chat.turns.iter().enumerate() {
            let answer: El = match &qa.answer {
                None => row().gap(10.0).items_center().child(Spinner::new().build(k)).child(text(format!("{} is reading your notes…", s.reader())).font(k.ty.ui).color(c.text_muted)),
                Some(Ok(a)) => markdown(s, &wikilinks(a, s), k),
                Some(Err(e)) => {
                    let q = qa.question.clone();
                    let again = Button::new("Ask again").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(move |s: &mut App| {
                        s.question = TextEdit::new(&q);
                        s.ask();
                    });
                    col().w_full().gap(10.0).child(Callout::danger().title("Couldn't answer").description(e.clone()).build(k)).child(again.build(k).key("ask-again").self_start())
                }
            };
            thread = thread.child(
                crate::theme::card(col(), k)
                    .child(row().gap(10.0).child(icon(g::COMMENTS, GLYPH, c.text_accent, k)).child(text(qa.question.clone()).font(s.prose(k)).color(c.text_base).wrap().shrink().selectable(true)))
                    .child(answer)
                    .key(format!("qa-{i}")),
            );
        }
    } else if s.snap.answers.is_empty() {
        let mut ex = col().gap(6.0).child(crate::theme::heading("Try asking", k));
        for (i, e) in EXAMPLES.iter().enumerate() {
            ex = ex.child(
                row()
                    .gap(8.0)
                    .px(12.0)
                    .py(8.0)
                    .radius(k.radius.md)
                    .border(1.0, c.border_weak)
                    .hover_fill(c.layer_01)
                    .items_center()
                    .role("button").keyboard(k).touch_target(k).label(*e)
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        s.question = TextEdit::new(EXAMPLES[i]);
                        tx.focus("ask-input", false);
                    })
                    .child(icon(g::COMMENTS, GLYPH_SMALL, c.icon_faint, k))
                    .child(text(*e).font(k.ty.ui).color(c.text_muted).wrap().shrink())
                    .key(format!("example-{i}")),
            );
        }
        thread = thread.child(ex);
    } else {
        thread = thread.child(saved_answers(s, k));
    }
    let composer = row()
        .w_full()
        .gap(8.0)
        .items_end()
        .child(
            TextArea::new(&s.question).label("Ask the library")
                .placeholder(if chat.is_some() { "Ask a follow-up…" } else { "Ask anything about the papers in your library…" })
                .auto_grow(2, 8)
                .width(None)
                .on_edit(|s: &mut App| &mut s.question)
                .on_submit(|s: &mut App, _: &mut Tx| s.ask())
                .build(&s.prose_editor(k))
                .key("ask-input")
                .grow(1.0)
                .shrink(),
        )
        .child(Button::new("Ask").variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).disabled(ready == 0 || chat.is_some_and(crate::state::Chat::waiting)).on_press(|s: &mut App| s.ask()).build(k).key("ask-btn"));
    let subtitle = format!(
        "{} searches the notes and full texts of your {ready} summarized paper{} and answers with citations you can {}",
        s.reader(),
        if ready == 1 { "" } else { "s" },
        if k.touch_controls() { "open." } else { "click. Return sends, Shift+Return adds a line." }
    );
    // A conversation reads down to the next question; a new one starts at the top.
    let body = match chat {
        Some(chat) => col().w_full().gap(16.0).child(chat_bar(s, chat, k)).child(thread).child(composer),
        None => col().w_full().gap(16.0).child(composer).child(thread),
    };
    page(s, "Ask the library", &subtitle, body, k)
}

/// What there is to do with the open conversation.
fn chat_bar(s: &App, chat: &crate::state::Chat, k: &Kit) -> El {
    let back = Button::new("New question").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(|s: &mut App, tx: &mut Tx| {
        s.chat = None;
        s.question = TextEdit::new("");
        tx.focus("ask-input", false);
    });
    let mut bar = row().w_full().gap(6.0).items_center().child(back.build(k).key("ask-new"));
    let Some(path) = chat.path.clone() else { return bar };
    let name = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    bar = bar.child(text(format!("Saved to answers/{name}")).font(k.ty.small).color(k.c.text_faint).truncate().shrink()).child(el_spacer());
    let copy = chat.turns.iter().filter_map(|t| Some(format!("**{}**\n\n{}", t.question, t.answer.as_ref()?.as_ref().ok()?))).collect::<Vec<_>>().join("\n\n");
    bar.child(gbtn(g::COPY, "Copy as Markdown", k).on_press(move |s: &mut App, tx: &mut Tx| {
        tx.copy(copy.clone());
        s.notify("Copied the conversation", false);
    }))
    // A phone's files are inside the app, where no other app opens them.
    .children((!crate::phone::MOBILE).then(|| {
        let path = path.clone();
        gbtn(g::FILE_TEXT, "Open the saved file", k).on_press(move |_: &mut App, tx: &mut Tx| { let _ = tx.open_path(&path); })
    }))
    // Not while an answer is on its way to it.
    .children((!chat.waiting() && s.snap.answers.iter().any(|a| a.path == path)).then(|| delete_answer(path.clone(), k).key("ask-delete")))
}

fn delete_answer(path: std::path::PathBuf, k: &Kit) -> El {
    gbtn(g::TRASH, "Delete the conversation", k).on_press(move |s: &mut App| {
        if s.chat.as_ref().is_some_and(|c| c.path.as_ref() == Some(&path)) {
            s.chat = None;
        }
        s.remove(crate::undo::Undoable::Answer(path.clone()), "Deleted a conversation");
    })
}

/// The questions asked before, to open or delete.
fn saved_answers(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let mut list = col().w_full().gap(2.0).child(crate::theme::heading("Earlier questions", k));
    for (i, one) in s.snap.answers.iter().enumerate() {
        let more = one.turns.len() - 1;
        let about = if more == 0 { ago(one.asked) } else { format!("{}, {more} follow-up{}", ago(one.asked), if more == 1 { "" } else { "s" }) };
        let open = one.clone();
        list = list.child(
            row()
                .key(format!("answer-{i}"))
                .w_full()
                .gap(8.0)
                .items_center()
                .px(12.0)
                .py(10.0)
                .radius(k.radius.sm)
                .hover_fill(c.hover)
                .role("button")
                .label(format!("Open the answer to: {}", one.title()))
                .keyboard(k)
                .on_press(move |s: &mut App| s.open_chat(&open))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text(one.title().to_owned()).font(crate::theme::item(k)).color(c.text_base).wrap().max_lines(2))
                        .child(text(about).font(k.ty.small).color(c.text_muted).truncate()),
                )
                .child(delete_answer(one.path.clone(), k).key(format!("answer-delete-{i}"))),
        );
    }
    list
}

pub fn tags(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let mut list = col().w_full().gap(2.0);
    if s.snap.tags.is_empty() {
        list = list.child(text(format!("No tags yet. {} tags each paper it reads, reusing your existing tags.", s.reader())).font(k.ty.ui).color(c.text_muted));
    }
    for t in &s.snap.tags {
        let tag = t.tag.clone();
        let renaming = s.rename_tag.as_ref().is_some_and(|(r, _)| r == &t.tag);
        let name: El = if renaming {
            let edit = &s.rename_tag.as_ref().unwrap().1;
            TextInput::new(edit).label(format!("Rename tag {}", t.tag))
                .on_edit_opt(|s: &mut App| s.rename_tag.as_mut().map(|(_, e)| e))
                .on_submit(|s: &mut App, _: &mut Tx| {
                    if let Some((from, e)) = s.rename_tag.take() {
                        s.send(Cmd::RenameTag(from, e.text.clone()));
                    }
                })
                .on_blur(|s: &mut App, _: &mut Tx| s.rename_tag = None)
                .build(k)
                .key("rename-tag")
                .w(260.0)
        } else {
            let tag = tag.clone();
            chip(&format!("#{}", t.tag), c.text_base, c.layer_02, k).role("link").keyboard(k).touch_target(k).hover_fill(c.layer_03).on_press(move |s: &mut App| s.set_filter(Filter::Tag(tag.clone())))
        };
        let (t1, t2) = (tag.clone(), tag.clone());
        list = list.child(
            row()
                .w_full()
                .gap(10.0)
                .px(10.0)
                .py(6.0)
                .radius(k.radius.md)
                .hover_fill(c.layer_01)
                .items_center()
                .child(name)
                .child(text(if s.compact.get() { t.count.to_string() } else { format!("{} paper{}", t.count, if t.count == 1 { "" } else { "s" }) }).font(k.ty.small).color(c.text_faint))
                .child(el_spacer())
                .child(
                    gbtn(g::PENCIL, &format!("Rename or merge tag {tag}"), k)
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            s.rename_tag = Some((t1.clone(), TextEdit::new(t1.clone())));
                            tx.focus("rename-tag", false);
                        })
                        .key(format!("rename-{tag}")),
                )
                .child(gbtn(g::TRASH, &format!("Delete tag {tag}"), k).on_press(move |s: &mut App| s.remove(crate::undo::Undoable::Tag(t2.clone()), format!("Deleted the tag #{t2}"))).key(format!("delete-{tag}")))
                .key(format!("tagrow-{tag}")),
        );
    }
    page(s, "Tags", "Rename a tag onto another to merge them. Every note on disk is updated too.", list, k)
}

/// Settings, in groups. Picks are saved at once and typed ones on leaving the field, but for the
/// library folder and the home base, which have a button.
pub fn settings(s: &App, k: &Kit) -> El {
    let mut body = col().w_full().gap(crate::theme::SECTION_GAP).child(fonts_group(s, k)).child(pdf_group(s, k)).child(reading_group(s, k)).child(home_base_group(s, k)).child(adding_group(s, k));
    if !crate::phone::MOBILE {
        body = body.child(library_group(s, k));
    }
    page(s, "Settings", &format!("Papers are read by {}.", s.describe_reader()), body.child(moving_group(s, k)), k)
}

fn fonts_group(s: &App, k: &Kit) -> El {
    use papyrus_core::ProseFont;
    let selected = usize::from(s.snap.config.prose_font == ProseFont::OpenMono);
    let picker = SegmentedControl::new(&["IBM Plex Sans", "Open Mono"], Some(selected))
        .fit()
        .on_pick(|s: &mut App, index, _: &mut Tx| {
            let font = if index == 0 { ProseFont::IbmPlexSans } else { ProseFont::OpenMono };
            if s.snap.config.prose_font != font {
                s.snap.config.prose_font = font;
                s.send(Cmd::SaveConfig(s.snap.config.clone()));
            }
        })
        .build(k)
        .key("prose-font")
        .self_start();
    let sample = text("After a night of sleep, participants recalled more of the word pairs they had learned the previous day.")
        .font(s.prose(k)).color(k.c.text_base).wrap().key("prose-sample");
    let input = col().w_full().gap(12.0).child(picker).child(sample);
    group("Fonts", vec![field("Prose", "Applies to readings, answers and notes on this device. Titles and controls stay in Open Mono.", input, k)], k)
}

fn pdf_group(s: &App, k: &Kit) -> El {
    let dark = rune_kit::Checkbox::new(s.snap.config.dark_pages).label("Dark pages while the app is dark").on_toggle(|s: &mut App| s.toggle_dark_pages()).build(k).key("set-dark-pages");
    group("PDF", vec![hinted(dark, "Light text on dark paper, with photos as they are. The PDF itself isn't changed. On this device.", k)], k)
}

/// Settings that belong together, under their name.
fn group(title: &str, fields: Vec<El>, k: &Kit) -> El {
    let c = &k.c;
    col()
        .w_full()
        .gap(8.0)
        .child(crate::theme::heading(title, k))
        .child(col().w_full().gap(24.0).px(16.0).py(16.0).radius(k.radius.lg).border(1.0, c.border_weak).children(fields))
        .key(format!("group-{title}"))
}

/// A setting: its name, its control, and what it does.
fn field(label: &str, hint: &str, input: El, k: &Kit) -> El {
    let el = col().w_full().gap(8.0).child(text(label.to_owned()).font(k.ty.ui_medium).color(k.c.text_base)).child(input);
    if hint.is_empty() { el } else { el.child(text(hint.to_owned()).font(k.ty.small).color(k.c.text_muted).wrap()) }
}

/// A checkbox and what it does, under its words.
fn hinted(check: El, hint: &str, k: &Kit) -> El {
    // A finger's checkbox is a tall row already.
    col().w_full().gap(if k.touch_controls() { 0.0 } else { 4.0 }).child(check).child(text(hint.to_owned()).font(k.ty.small).color(k.c.text_muted).wrap().pl(28.0))
}

/// A setting that is typed: saved with Enter, or on leaving it.
fn typed(label: &str, edit: &TextEdit, of: fn(&mut App) -> &mut TextEdit, placeholder: &str, key: &str, k: &Kit) -> El {
    TextInput::new(edit).label(label.to_owned()).placeholder(placeholder).on_edit(of).on_submit(|s: &mut App, _: &mut Tx| s.save_typed()).on_blur(|s: &mut App, _: &mut Tx| s.save_typed()).build(k).key(key.to_owned())
}

/// Pick a Claude model: its family, then a version of it or whichever is the latest.
pub fn model_picker(model: &str, key: &str, k: &Kit, pick: fn(&mut App, String)) -> El {
    let at = model_parts(model);
    let names: Vec<&str> = FAMILIES.iter().map(|f| f.name).collect();
    let family = SegmentedControl::new(&names, at.as_ref().map(|(i, _)| *i)).fit().on_pick(move |s: &mut App, i, _: &mut Tx| pick(s, FAMILIES[i.min(FAMILIES.len() - 1)].alias.into())).build(k).key(format!("{key}-family")).self_start();
    let out = col().gap(8.0).child(family);
    let Some((i, version)) = at else {
        return out.child(text(format!("Set to {}", model.trim())).font(k.ty.small).color(k.c.text_muted)).key(key.to_owned());
    };
    let f = &FAMILIES[i];
    let mut labels = vec!["Latest"];
    labels.extend(f.versions);
    // One not in the list, set by hand: it has a place of its own.
    let other = version.as_deref().filter(|v| !f.versions.contains(v));
    labels.extend(other);
    let chosen = version.as_deref().map_or(Some(0), |v| labels.iter().position(|l| *l == v));
    let ids: Vec<String> = std::iter::once(f.alias.to_string()).chain(labels[1..].iter().map(|v| f.id(v))).collect();
    out.child(SegmentedControl::new(&labels, chosen).fit().on_pick(move |s: &mut App, i, _: &mut Tx| pick(s, ids[i.min(ids.len() - 1)].clone())).build(k).key(format!("{key}-version")).self_start()).key(key.to_owned())
}

/// The thinking levels; a phone has no room for "Medium".
pub fn effort_names(s: &App) -> [&'static str; 5] {
    ["Low", if s.compact.get() { "Med" } else { "Medium" }, "High", "XHigh", "Max"]
}

/// What a family is good for, and what "Latest" means.
fn model_hint(model: &str) -> String {
    let Some((i, version)) = model_parts(model) else { return "This model was set by hand. Pick one above to change it.".into() };
    let f = &FAMILIES[i];
    let about = match f.alias {
        "opus" => "Opus reads most thoroughly.",
        "sonnet" => "Sonnet is faster and uses less of your plan.",
        _ => "Haiku is the quickest and uses the least of your plan.",
    };
    match version {
        None => format!("{about} Latest moves to new versions by itself: {} {} when this Papyrus was made.", f.name, f.versions[0]),
        Some(v) => format!("{about} It stays on {} {v} until you change it.", f.name),
    }
}

/// How papers are read: by this device, or by its home base, whose settings these are then.
fn reading_group(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let home = s.on_home_base();
    let status = &s.home.status;
    let harness = s.reading_harness();
    let reader = harness.name();
    let now = s.reading_now();
    let note = |words: String| text(words).font(k.ty.small).color(c.text_muted).wrap();
    if home && !(s.home.reached && status.reading_settable) {
        let words = if !s.home.reached {
            "The home base reads the papers. Its model and thinking level can be changed here once it can be reached."
        } else {
            "The home base reads the papers. Update Papyrus on it to change its model and thinking level from here."
        };
        return group("Reading", vec![note(words.into())], k);
    }
    let mut fields = Vec::new();
    if home {
        fields.push(note("Your home base reads the papers, so this is how it reads, for all your devices.".into()));
    }
    // A home base from before the reader could be chosen from here doesn't say what it has.
    if home && status.readers.is_empty() {
        fields.push(field("Reader", "Update Papyrus on the home base to change its reader from here.", text(harness.program()).font(k.ty.ui).color(c.text_base), k));
    } else {
        let about = match harness {
            Harness::Claude => "Uses your own Claude login. Claude can open only the library's own files.",
            Harness::Pi => "pi reads with the models you are signed in to in pi. Papyrus can't keep pi to the library's own files: a PDF with hidden instructions could try to have it open others.",
            Harness::Codex => "Uses your own ChatGPT login in Codex. Codex can open the library's own files and the system's, and none of your others.",
        };
        let missing: Vec<&str> = Harness::ALL.iter().filter(|h| status.readers.iter().any(|r| r.harness == h.as_str() && !r.installed)).map(|h| h.program()).collect();
        let about = match (home, missing.as_slice()) {
            (false, _) | (_, []) => about.to_string(),
            (true, missing) => format!("{about} Not installed on the home base: {}. Install and sign in there to use {}.", missing.join(", "), if missing.len() == 1 { "it" } else { "them" }),
        };
        let names = Harness::ALL.map(|h| h.program());
        let pick = SegmentedControl::new(&names, Harness::ALL.iter().position(|h| *h == harness)).fit().on_pick(|s: &mut App, i, _: &mut Tx| s.pick_harness(Harness::ALL[i.min(Harness::ALL.len() - 1)]));
        fields.push(field("Reader", &about, pick.build(k).key("set-harness").self_start(), k));
    }
    fields.push(match harness {
        Harness::Claude => field("Model", &model_hint(&now.model), model_picker(&now.model, "set-model", k, |s, m| s.set_reading_to(|r| r.model = m)), k),
        other if home => field("Model", &format!("{}'s model is chosen in the home base's own settings.", other.name()), text(if now.model.is_empty() { format!("{}'s default model", other.name()) } else { model_name(&now.model) }).font(k.ty.ui).color(c.text_base), k),
        Harness::Pi => field("Model", "As pi names it: provider/model (`pi --list-models` lists yours). Empty for the default set in pi.", typed("Model", &s.settings_pi_model, |s| &mut s.settings_pi_model, "pi's default model", "set-pi-model", k), k),
        Harness::Codex => field("Model", "As Codex names it (`/model` in Codex lists yours). Empty for Codex's default.", typed("Model", &s.settings_codex_model, |s| &mut s.settings_codex_model, "Codex's default model", "set-codex-model", k), k),
    });
    let effort = SegmentedControl::new(&effort_names(s), EFFORTS.iter().position(|e| *e == now.effort)).on_pick(|s: &mut App, i, _: &mut Tx| s.set_reading_to(|r| r.effort = EFFORTS[i.min(4)].into()));
    // Five levels need a phone's whole width.
    let effort = if s.compact.get() { effort.width(None).build(k) } else { effort.fit().build(k).self_start() };
    fields.push(field("Thinking", "Higher levels read more carefully, take longer and use more of your plan. Medium suits most papers.", effort.key("set-effort"), k));
    fields.push(hinted(
        rune_kit::Checkbox::new(now.show_figures)
            .label(format!("Let {reader} look at the figures"))
            .on_toggle(|s: &mut App| s.set_reading_to(|r| r.show_figures = !r.show_figures))
            .build(k)
            .key("set-show-figures"),
        "It then sees the plots, not only their captions. Takes longer and uses more of your plan.",
        k,
    ));
    if !home {
        let (label, edit, of, key): (_, _, fn(&mut App) -> &mut TextEdit, _) = match harness {
            Harness::Claude => ("Claude Code program", &s.settings_claude, |s| &mut s.settings_claude, "set-claude"),
            Harness::Pi => ("pi program", &s.settings_pi_path, |s| &mut s.settings_pi_path, "set-pi-path"),
            Harness::Codex => ("Codex program", &s.settings_codex_path, |s| &mut s.settings_codex_path, "set-codex-path"),
        };
        let exe = harness.exe();
        let hint = match papyrus_core::agent::find_harness(harness, Some(&edit.text)) {
            Some(p) => format!("Using {}.", p.display()),
            None => format!("Not found. Install it, or enter the path to `{exe}`."),
        };
        fields.push(field(label, &hint, typed(label, edit, of, "found by itself", key, k), k));
    }
    group("Reading", fields, k)
}

/// The home base this copy syncs with, how it stands, and what is kept here.
fn home_base_group(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let asked = s.settings_home.text.trim();
    let changed = asked != s.snap.config.home_base.trim();
    let input = TextInput::new(&s.settings_home).label("Home base address").placeholder("none").on_edit(|s: &mut App| &mut s.settings_home).on_submit(|s: &mut App, _: &mut Tx| s.save_home_base()).build(k).key("set-home").shrink();
    let button = changed.then(|| {
        Button::new(if asked.is_empty() { "Read on this device" } else { "Connect" }).variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).on_press(|s: &mut App| s.save_home_base()).build(k).key("save-home")
    });
    let hint = if crate::phone::MOBILE {
        "The Tailscale name of the computer that holds the library and reads the papers."
    } else if s.on_home_base() {
        "The Tailscale name of the computer that holds the library and reads the papers. Your edits wait here while it can't be reached. Clear it to read papers on this device again."
    } else {
        "An always-on computer that holds the library and reads the papers for all your devices, running `papyrus-cli serve`. Enter its Tailscale name. This library's papers are then added to it, and this device keeps a copy."
    };
    let mut fields = vec![field("Computer", hint, row().w_full().gap(8.0).items_center().child(input).children(button), k)];
    if s.on_home_base() {
        let h = &s.home;
        let papers = h.status.papers;
        let line = |mark: El, words: String| row().w_full().gap(8.0).items_center().child(mark).child(text(words).font(k.ty.ui).color(c.text_base).wrap().shrink());
        fields.insert(
            0,
            match &h.error {
                Some(e) => Callout::warning().title(if h.reached { "The last sync failed" } else { "Can't reach the home base" }).description(format!("{e}\n{}. Papyrus keeps trying.", crate::home::synced(h))).build(k),
                None if h.reached => line(icon(g::CHECK, GLYPH, c.success.icon, k), format!("Connected, {papers} paper{}. {}.", if papers == 1 { "" } else { "s" }, crate::home::synced(h))),
                None => line(Spinner::new().build(k), "Connecting…".into()),
            }
            .key("home-status"),
        );
        fields.push(hinted(
            rune_kit::Checkbox::new(s.snap.config.keeps_all_files())
                .label(if s.compact.get() { "Keep every PDF and figure" } else { "Keep every PDF and figure on this device" })
                .on_toggle(|s: &mut App| {
                    s.snap.config.keep_files = if s.snap.config.keeps_all_files() { "some" } else { "all" }.into();
                    s.save_settings();
                })
                .build(k)
                .key("keep-files"),
            "When off, only those of papers you are reading, starred or added lately are kept, and the rest are fetched when you open them. Readings and notes are always here.",
            k,
        ));
    }
    group("Home base", fields, k)
}

/// Where new papers and their PDFs come from.
fn adding_group(s: &App, k: &Kit) -> El {
    let outline = |label: String| Button::new(label).variant(ButtonVariant::Outline).control_size(ControlSize::Small);
    let mut fields = Vec::new();
    if !crate::phone::MOBILE {
        let inbox = s.root.join("inbox");
        fields.push(field(
            "Inbox",
            &format!("PDFs saved in {} are added and moved out of it. Point your browser's downloads for papers here.", inbox.display()),
            outline(format!("{} Open the inbox", g::FOLDER_OPEN))
                .on_press(move |_: &mut App, tx: &mut Tx| {
                    let _ = std::fs::create_dir_all(&inbox);
                    let _ = tx.open_path(&inbox);
                })
                .build(k)
                .key("open-inbox")
                .self_start(),
            k,
        ));
        fields.push(field(
            "Watch folder (optional)",
            "Also adds PDFs from a folder of your own, such as Downloads. Papyrus copies from it and never deletes anything there.",
            row().w_full().gap(8.0).items_center().child(typed("Watch folder", &s.settings_watch, |s| &mut s.settings_watch, "~/Downloads/papers", "set-watch", k).shrink()).child(
                outline(format!("{} Choose…", g::FOLDER_OPEN))
                    .on_press(|_: &mut App, tx: &mut Tx| {
                        let opts = rune::FileDialogOptions { title: "Folder to watch for new PDFs".into(), ..rune::FileDialogOptions::default() };
                        tx.open_folder(opts, |s: &mut App, r, _: &mut Tx| {
                            if let Ok(Some(dir)) = r {
                                s.settings_watch = TextEdit::new(dir.display().to_string());
                                s.save_settings();
                            }
                        });
                    })
                    .build(k)
                    .key("choose-watch"),
            ),
            k,
        ));
    }
    fields.push(field(
        "Your library's access (optional)",
        "Your university library's proxy link, from its off-campus access help. A paper with no open copy then gets a button that opens it through your library.",
        typed("Library proxy address", &s.settings_proxy, |s| &mut s.settings_proxy, "https://login.ezproxy.yourlibrary.edu/login?url=", "set-proxy", k),
        k,
    ));
    // The home base looks for PDFs itself, with its own.
    if !s.on_home_base() {
        fields.push(field(
            "E-mail for Unpaywall (optional)",
            "Unpaywall finds open copies of papers and asks for an e-mail address. It is sent only there.",
            typed("Email for Unpaywall", &s.settings_email, |s| &mut s.settings_email, "you@university.edu", "set-email", k),
            k,
        ));
    }
    group("Adding papers", fields, k)
}

/// Where the library is on this computer.
fn library_group(s: &App, k: &Kit) -> El {
    let changed = s.settings_library.text.trim() != s.snap.config.library.trim();
    let input = TextInput::new(&s.settings_library).label("Library folder").placeholder("~/Papyrus").on_edit(|s: &mut App| &mut s.settings_library).on_submit(|s: &mut App, _: &mut Tx| s.save_library_folder()).build(k).key("set-library").shrink();
    let button = if changed {
        Button::new("Use this folder").variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).on_press(|s: &mut App| s.save_library_folder()).build(k).key("save-library")
    } else {
        Button::new(format!("{} Open", g::FOLDER_OPEN)).variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(|s: &mut App, tx: &mut Tx| { let _ = tx.open_path(&s.root); }).build(k).key("open-root")
    };
    let hint = format!("Open now: {}. It holds your PDFs and one Markdown note per paper, and opens as an Obsidian vault. Settings are in {}.", s.root.display(), papyrus_core::config_path().display());
    group("Library", vec![field("Folder", &hint, row().w_full().gap(8.0).items_center().child(input).child(button), k)], k)
}

/// Taking papers out, and in from elsewhere.
fn moving_group(s: &App, k: &Kit) -> El {
    let n = s.snap.papers.len();
    let small = |label: String| Button::new(label).variant(ButtonVariant::Outline).control_size(ControlSize::Small);
    let what = if s.compact.get() { "Notes, highlights, stars and reading status." } else { "Turn this off to share only the papers and their readings." };
    let personal = rune_kit::Checkbox::new(s.export_personal)
        .label(if s.compact.get() { "Include what is mine" } else { "Include my notes, highlights, stars and reading status" })
        .on_toggle(|s: &mut App| s.export_personal = !s.export_personal)
        .build(k)
        .key("export-personal");
    let export = field(
        "Export",
        "One .papyrus file with your papers, their readings and PDFs.",
        row()
            .gap(10.0)
            .items_center()
            .child(small(format!("{} Export the library…", g::DOWNLOAD)).disabled(n == 0).on_press(|s: &mut App, tx: &mut Tx| s.export(None, "Papyrus library", tx)).build(k).key("export-library"))
            .child(text(format!("{n} paper{}", if n == 1 { "" } else { "s" })).font(k.ty.small).color(k.c.text_faint)),
        k,
    );
    let import = field(
        "Import",
        "A .papyrus file, or a BibTeX or RIS export (with files) from Zotero, Mendeley or EndNote. Nothing here is overwritten. Papers that come without a reading wait until you ask for one.",
        small(format!("{} Import…", g::UPLOAD)).on_press(|s: &mut App, tx: &mut Tx| s.import_dialog(tx)).build(k).key("import-file").self_start(),
        k,
    );
    group("Export and import", vec![export, hinted(personal, what, k), import], k)
}

const SOURCES: [(&str, &str); 3] = [("arXiv", "arxiv"), ("bioRxiv / medRxiv", "preprints"), ("PubMed", "pubmed")];

/// New papers from followed topics.
pub fn feed(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let c = &k.c;
    let mut body = col().w_full().gap(16.0);

    // Follow a topic.
    let subjects = papyrus_core::fetch::BIORXIV_SUBJECTS;
    let mut sources = row().gap(6.0).flex_wrap().items_center();
    if let Some(i) = s.feed_subject {
        sources = sources.child(text(format!("Everything new in bioRxiv {}, narrowed by the words if you type any", papyrus_core::fetch::subject_label(subjects[i]))).font(k.ty.small).color(c.text_muted)).child(
            action_chip(g::TIMES, "Clear", c.text_muted, rune::Color::TRANSPARENT, k).border(1.0, c.border_weak).role("button").keyboard(k).label("Clear subject").on_press(|s: &mut App| s.feed_subject = None).key("subject-clear"),
        );
    } else {
        sources = sources.child(text("in").font(k.ty.small).color(c.text_muted));
    }
    // Or a whole bioRxiv subject: a searchable list that scrolls, so it fits any window.
    let options: Vec<rune_kit::ComboboxOption> = subjects.iter().map(|sub| rune_kit::ComboboxOption::new(*sub, papyrus_core::fetch::subject_label(sub))).collect();
    let menu = rune_kit::Combobox::new("subject-menu", &s.subject_combo, &options, |s: &mut App| &mut s.subject_combo)
        .label("bioRxiv subject")
        .trigger(action_chip(g::FOLDER, "bioRxiv subject…", c.text_muted, rune::Color::TRANSPARENT, k).border(1.0, c.border_weak).hover_fill(c.layer_01).key("subject-btn"))
        .current(s.feed_subject.map(|i| subjects[i]))
        .search_placeholder("Find a subject…")
        .max_height(320.0)
        .menu_min_width(280.0)
        .on_choose(|s: &mut App, id: &str, tx: &mut Tx| {
            s.feed_subject = papyrus_core::fetch::BIORXIV_SUBJECTS.iter().position(|x| *x == id);
            tx.focus("feed-input", false);
        });
    for (i, (label, _)) in SOURCES.iter().enumerate().filter(|_| s.feed_subject.is_none()) {
        let on = s.feed_sources[i];
        sources = sources.child(
            action_chip(if on { g::CHECK_SQUARE } else { g::SQUARE_O }, label, if on { c.text_base } else { c.text_muted }, if on { c.layer_02 } else { rune::Color::TRANSPARENT }, k)
                .border(1.0, c.border_weak)
                .role("checkbox").keyboard(k)
                .checked(on)
                .on_press(move |s: &mut App| s.feed_sources[i] = !s.feed_sources[i])
                .key(format!("src-{i}")),
        );
    }
    body = body.child(
        col()
            .w_full()
            .gap(8.0)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(
                        TextInput::new(&s.feed_query).label("Topic to follow")
                            .placeholder(match (s.feed_subject.is_some(), s.compact.get()) {
                                (true, true) => "Optional keywords",
                                (true, false) => "Optional words to narrow it, e.g. single cell",
                                (false, true) => "A topic to follow",
                                (false, false) => "A topic to follow, e.g. spatial transcriptomics",
                            })
                            .on_edit(|s: &mut App| &mut s.feed_query)
                            .on_submit(|s: &mut App, _: &mut Tx| {
                                let q = s.feed_query.text.clone();
                                s.follow(&q);
                            })
                            .build(k)
                            .key("feed-input")
                            .grow(1.0)
                            .shrink(),
                    )
                    .child(Button::new("Follow").variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).on_press(|s: &mut App| {
                        let q = s.feed_query.text.clone();
                        s.follow(&q);
                    })
                    .build(k)
                    .key("feed-follow")),
            )
            .child(sources.child(menu.build(k, layer)))
            .child(
                row().w_full().gap(6.0).flex_wrap().items_center().child(text("Looking for one paper?").font(k.ty.small).color(c.text_muted)).child(
                    row().min_h(24.0).touch_target(k).items_center().child(text("Add it by its title").font(k.ty.small_medium).color(c.text_accent)).role("button").keyboard(k).on_press(|s: &mut App, tx: &mut Tx| {
                        s.go(Page::Library);
                        s.add_open = true;
                        tx.focus("add-input", true);
                    }).key("feed-to-add"),
                ),
            ),
    );

    // Suggestions: the library's main tags not followed yet.
    if s.snap.feeds.len() < 8 {
        let followed: Vec<String> = s.snap.feeds.iter().map(|f| f.query.to_lowercase()).collect();
        let sugg: Vec<String> = s.snap.tags.iter().map(|t| t.tag.replace('-', " ")).filter(|t| !followed.contains(t)).take(6).collect();
        if !sugg.is_empty() {
            let mut r = row().w_full().gap(6.0).flex_wrap().items_center().child(text("From your tags:").font(k.ty.small).color(c.text_faint));
            for t in sugg {
                let q = t.clone();
                r = r.child(action_chip(g::PLUS, &t, c.text_muted, rune::Color::TRANSPARENT, k).border(1.0, c.border_weak).hover_fill(c.layer_01).role("button").keyboard(k).on_press(move |s: &mut App| s.follow(&q)).key(format!("sugg-{t}")));
            }
            body = body.child(r);
        }
    }

    // Followed topics.
    let query = s.snap.feed.query;
    if !s.snap.feeds.is_empty() {
        let mut r = row().w_full().gap(6.0).flex_wrap().items_center();
        let all = query.topic.is_none();
        r = r.child(chip("All", if all { c.text_base } else { c.text_muted }, if all { c.layer_02 } else { rune::Color::TRANSPARENT }, k).border(1.0, c.border_weak).role("button").keyboard(k).touch_target(k).a11y_selected(all).on_press(|s: &mut App| s.show_feed(None, 0)).key("feed-all"));
        for f in &s.snap.feeds {
            let id = f.id;
            let on = query.topic == Some(id);
            let label = if f.unseen > 0 { format!("{}  {}", f.query, f.unseen) } else { f.query.clone() };
            let checked = f.checked_at.map(|t| format!("checked {}", ago(t))).unwrap_or_else(|| "not checked yet".into());
            let query = f.query.clone();
            let x = gbtn(g::TIMES, &format!("Stop following {}", f.query), k).key(format!("unfollow-{id}")).on_press(move |s: &mut App| {
                s.remove(crate::undo::Undoable::Feed(id), format!("Stopped following “{query}”"));
                if on {
                    s.show_feed(None, 0);
                }
            });
            r = r.child(
                row().items_center().max_w((s.width.get() - 32.0).clamp(160.0, 480.0)).border(1.0, c.border_weak).radius(12.0)
                    .fill(if on { c.layer_02 } else { rune::Color::TRANSPARENT })
                    .child(action_chip(g::RSS, &label, if on { c.text_base } else { c.text_muted }, rune::Color::TRANSPARENT, k)
                        .role("button").keyboard(k).shrink().a11y_selected(on)
                        .label(if f.unseen > 0 { format!("{label} unseen") } else { label.clone() })
                        .hover_fill(c.layer_01)
                        .help(format!("{}; {checked}", f.sources.join(", ")))
                        .on_press(move |s: &mut App| s.show_feed((!on).then_some(id), 0))
                        .key(format!("feed-{id}")))
                    .child(x),
            );
        }
        r = r.child(el_spacer());
        if s.feeds_checking {
            r = r.child(Spinner::new().build(k)).child(text("Looking…").font(k.ty.small).color(c.text_muted));
        } else {
            r = r.child(Button::new(format!("{} Check now", g::REFRESH)).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut App| {
                s.feeds_checking = true;
                s.send(Cmd::CheckFeeds(None));
            })
            .build(k)
            .key("feed-check"));
        }
        if all && s.unseen_feed_items() > 0 {
            r = r.child(Button::new(format!("Mark all {} seen", s.unseen_feed_items())).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut App| s.send(Cmd::MarkFeedsSeen)).build(k).key("feed-seen"));
        }
        body = body.child(r);
    }

    // Papers found.
    if query.page > 0 || s.snap.feed.more {
        let button = |label| Button::new(label).variant(ButtonVariant::Outline).control_size(ControlSize::Small);
        body = body.child(row().gap(8.0).items_center()
            .child(button("Newer").disabled(query.page == 0).on_press(move |s: &mut App| s.show_feed(query.topic, query.page.saturating_sub(1))).build(k).key("feed-newer"))
            .child(text(format!("Page {}", query.page + 1)).font(k.ty.small).color(c.text_muted))
            .child(button("Older").disabled(!s.snap.feed.more).on_press(move |s: &mut App| s.show_feed(query.topic, query.page + 1)).build(k).key("feed-older")));
    }
    let items = s.feed_visible();
    if s.snap.feeds.is_empty() {
        body = body.child(Callout::info().title("Follow the topics you work on").description("Papyrus looks for new papers on arXiv, bioRxiv and medRxiv, and in PubMed if you tick it, every six hours while it runs. Follow words, or everything new in a bioRxiv subject such as Genomics. Add the ones you want with one click and they are read for you.").build(k));
    } else if items.is_empty() {
        body = body.child(text("Nothing new. Papers already in your library are left out.").font(k.ty.ui).color(c.text_muted));
    }
    for it in items {
        let iid = it.id;
        let ident = it.ident.clone();
        let url = it.url.clone();
        // The one the keys act on (j/k, a, x, o) is outlined.
        let border = if s.feed_at == Some(iid) { (2.0, c.text_accent) } else if it.seen { (1.0, c.border_weak) } else { (1.0, c.border_base) };
        let mut card = crate::theme::card(col(), k).gap(12.0).border(border.0, border.1);
        let mut head = row().w_full().gap(8.0);
        if !it.seen {
            head = head.child(rune::el().w(7.0).h(7.0).radius(k.radius.sm).fill(c.text_accent).mt(6.0));
        }
        head = head.child(text(it.title.clone()).font(crate::theme::section(k)).color(c.text_strong).wrap().selectable(true).shrink().grow(1.0));
        let byline = col().w_full().gap(4.0)
            .children((!it.authors.is_empty()).then(|| text(it.authors.clone()).font(k.ty.small).color(c.text_muted).truncate()))
            .child(text(format!("{}, {}", it.source, short_date(&it.date))).font(k.ty.small).color(c.text_muted).truncate());
        card = card.child(col().w_full().gap(8.0).child(head).child(byline));
        if !it.abstract_.is_empty() {
            card = card.child(text(it.abstract_.trim_start_matches("Abstract").trim_start().to_owned()).font(s.excerpt(k)).color(c.text_base).wrap().max_lines(4).selectable(true));
        }
        let add = if s.width.get() < 370.0 { "Add" } else { "Add to library" };
        card = card.child(
            row()
                .w_full()
                .gap(6.0)
                .flex_wrap()
                .child(
                    Button::new(format!("{} {add}", g::PLUS))
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Small)
                        .help("It is read once the PDF is fetched")
                        .on_press(move |s: &mut App| s.send(Cmd::AddFromFeed(iid, ident.clone())))
                        .build(k)
                        .key(format!("feed-add-{iid}")),
                )
                .child(Button::new(format!("{} Open", g::EXTERNAL)).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(move |_: &mut App, tx: &mut Tx| { let _ = tx.open_url(&url); }).build(k))
                .child(el_spacer())
                .child(Button::new("Dismiss").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(move |s: &mut App| s.remove(crate::undo::Undoable::FeedItem(iid), "Dismissed a paper")).build(k).key(format!("feed-dismiss-{iid}"))),
        );
        // The words of the topic that found it (a bioRxiv subject has none to mark).
        let topic = s.snap.feeds.iter().find(|f| f.id == it.feed_id).filter(|f| !f.sources.iter().any(|x| x.starts_with("biorxiv:")));
        let words = topic.map(|f| crate::theme::terms(&f.query)).unwrap_or_default();
        body = body.child(crate::theme::mark(card, &words, k).key(format!("item-{iid}")));
    }
    page(s, "Following", "New papers on the topics you follow. Add what's worth reading.", body, k)
}

const COMPARE: &str = "Papers side by side: designs, data, results, where they agree and disagree.";

/// The saved comparisons, and how to make one.
fn comparisons(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let mut body = col().w_full().gap(16.0).child(
        Button::new("Select papers to compare")
            .variant(ButtonVariant::Contrast)
            .control_size(ControlSize::Regular)
            .on_press(|s: &mut App| {
                s.go(Page::Library);
                s.set_selecting(true);
            })
            .build(k)
            .key("compare-pick")
            .self_start(),
    );
    if s.snap.comparisons.is_empty() {
        body = body.child(text("Select two or more papers that have been read, then press Compare. Your comparisons are kept here.").font(k.ty.ui).color(c.text_muted).wrap());
        return page(s, "Compare", COMPARE, body, k);
    }
    let mut list = col().w_full().gap(2.0);
    for (i, one) in s.snap.comparisons.iter().enumerate() {
        let names: Vec<String> = one.papers.iter().map(|key| s.by_key(key).map_or_else(|| key.clone(), |p| p.display_title().to_owned())).collect();
        let about = if one.focus.is_empty() { ago(one.generated) } else { format!("On {}, {}", one.focus, ago(one.generated)) };
        let open = one.clone();
        list = list.child(
            row()
                .key(format!("comparison-{i}"))
                .w_full()
                .gap(8.0)
                .items_center()
                .px(12.0)
                .py(10.0)
                .radius(k.radius.sm)
                .hover_fill(c.hover)
                .role("button")
                .label(format!("Open the comparison of {}", names.join(" and ")))
                .keyboard(k)
                .on_press(move |s: &mut App| s.open_comparison(&open))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(4.0)
                        .children(names.into_iter().map(|n| text(n).font(crate::theme::item(k)).color(c.text_base).truncate()))
                        .child(text(about).font(k.ty.small).color(c.text_muted).truncate()),
                )
                .child(delete_comparison(one, k).key(format!("comparison-delete-{i}"))),
        );
    }
    page(s, "Compare", COMPARE, body.child(list), k)
}

fn delete_comparison(c: &papyrus_core::Comparison, k: &Kit) -> El {
    let what = crate::undo::Undoable::Comparison(c.papers.clone(), c.focus.clone());
    gbtn(g::TRASH, "Delete the comparison", k).on_press(move |s: &mut App| {
        s.compare = None;
        s.remove(what.clone(), "Deleted a comparison");
    })
}

/// A comparison: the one just asked for, or a saved one. Without either, the saved ones.
pub fn compare(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let Some(run) = &s.compare else { return comparisons(s, k) };
    let mut chips = row().w_full().gap(6.0).flex_wrap().items_center();
    for id in &run.ids {
        if let Some(p) = s.paper(*id) {
            let key = p.key.clone();
            chips = chips.child(chip(&p.key, c.text_base, c.layer_02, k).hover_fill(c.layer_03).help(p.display_title().to_owned()).role("link").keyboard(k).touch_target(k).on_press(move |s: &mut App| s.open_key(&key)));
        }
    }
    if !run.focus.is_empty() {
        chips = chips.child(text(format!("focus: {}", run.focus)).font(k.ty.small).color(c.text_muted));
    }
    let back = (!s.snap.comparisons.is_empty()).then(|| Button::new("All comparisons").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(|s: &mut App| s.compare = None).build(k).key("compare-all").self_start());
    let mut body = col().w_full().gap(16.0).children(back).child(chips);
    match &run.result {
        None => {
            body = body.child(
                crate::theme::card(row(), k)
                    .items_center()
                    .child(Spinner::new().build(k))
                    .child(text(format!("{} is reading the {} papers and comparing them. This takes a minute or two.", s.reader(), run.ids.len())).font(k.ty.ui).color(c.text_muted).wrap().shrink()),
            );
        }
        Some(Err(e)) => body = body.child(Callout::danger().title("Couldn't compare").description(e.clone()).build(k)),
        Some(Ok((md, path))) => {
            let path = path.clone();
            let copy = md.clone();
            let saved = s.snap.comparisons.iter().find(|c| c.path == path);
            body = body
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .items_center()
                        .child(text(format!("Saved to comparisons/{}", path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())).font(k.ty.small).color(c.text_faint).truncate().shrink())
                        .child(el_spacer())
                        .child(gbtn(g::COPY, "Copy as Markdown", k).on_press(move |s: &mut App, tx: &mut Tx| {
                            tx.copy(copy.clone());
                            s.notify("Copied the comparison", false);
                        }))
                        // A phone's files are inside the app, where no other app opens them.
                        .children((!crate::phone::MOBILE).then(|| gbtn(g::FILE_TEXT, "Open the saved file", k).on_press(move |_: &mut App, tx: &mut Tx| { let _ = tx.open_path(&path); })))
                        .children(saved.map(|c| delete_comparison(c, k).key("comparison-delete"))),
                )
                .child(markdown(s, &wikilinks_short(md, s), k).key("compare-md"));
        }
    }
    page(s, "Compare", COMPARE, body, k)
}

/// "2026-12-15" → "15 Dec 2026" (the year only when it isn't this one).
fn short_date(d: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let parts: Vec<&str> = d.split('-').collect();
    let (Some(y), Some(m), Some(day)) = (parts.first(), parts.get(1).and_then(|m| m.parse::<usize>().ok()), parts.get(2).and_then(|d| d.get(..2)).and_then(|d| d.parse::<u32>().ok())) else {
        return d.to_string();
    };
    let Some(month) = m.checked_sub(1).and_then(|i| MONTHS.get(i)) else { return d.to_string() };
    let this_year = 1970 + papyrus_core::db::now() / 31_556_952;
    if y.parse::<i64>().ok() == Some(this_year) { format!("{day} {month}") } else { format!("{day} {month} {y}") }
}

/// The reading queue: the paper being read, those waiting, those that failed, and what was
/// read this session.
pub fn queue(s: &App, k: &Kit) -> El {
    use crate::queue::{Outcome, duration};
    let c = &k.c;
    let q = s.queue();
    let title = |id: i64| s.paper(id).map(|p| p.display_title().to_owned()).unwrap_or_else(|| "A removed paper".into());
    // A paper's title, opening it.
    let link = |id: i64, font| {
        text(title(id)).font(font).color(c.text_base).truncate().shrink().min_w(0.0).cursor(rune::Cursor::Pointer).role("link").keyboard(k).touch_target(k).on_press(move |s: &mut App| {
            s.set_filter(Filter::All);
            s.open_paper_from(id, Page::Queue);
        })
    };
    let heading = |label: String| crate::theme::heading(label, k);
    let small = |label: String, variant: ButtonVariant| Button::new(label).variant(variant).control_size(ControlSize::Small);
    let card = || crate::theme::card(col(), k);
    let failed: Vec<&papyrus_core::Paper> = s.snap.papers.iter().filter(|p| p.status == papyrus_core::Status::Failed).collect();
    let mut body = col().w_full().gap(24.0);

    // The home base, while something is amiss or waits for it.
    if s.on_home_base() {
        let h = &s.home;
        if let Some(e) = &h.error {
            body = body.child(Callout::warning().title(if h.reached { "The last sync failed" } else { "Can't reach the home base" }).description(format!("{e}\n{}. What you do here is kept and sent once it answers.", crate::home::synced(h))).build(k));
        }
        if !h.waiting.is_empty() {
            const SHOWN: usize = 12;
            let mut rows = col().w_full().gap(4.0);
            for (i, line) in h.waiting.iter().take(SHOWN).enumerate() {
                rows = rows.child(row().w_full().gap(10.0).px(10.0).items_center().child(icon(g::UPLOAD, GLYPH_SMALL, c.icon_faint, k)).child(text(line.clone()).font(k.ty.ui).color(c.text_muted).truncate().shrink()).key(format!("sending-{i}")));
            }
            if h.waiting.len() > SHOWN {
                rows = rows.child(text(format!("and {} more", h.waiting.len() - SHOWN)).font(k.ty.small).color(c.text_faint).px(10.0));
            }
            body = body.child(col().w_full().gap(8.0).child(heading(format!("Waiting to be sent ({})", h.waiting.len()))).child(rows));
        }
    }

    // Pause or go on.
    let pending = q.waiting.len() + usize::from(q.running.is_some());
    if let Some(why) = q.held.as_ref().filter(|_| !q.paused && q.running.is_none() && pending > 0) {
        let n = q.waiting.len();
        let papers = if n == 1 { "One paper waits".to_string() } else { format!("{n} papers wait") };
        body = body.child(
            col()
                .w_full()
                .gap(10.0)
                .child(Callout::warning().title(why.clone()).description(format!("{papers}, and nothing is lost. Papyrus tries again every {} minutes and goes on by itself once it can.", papyrus_core::queue::HELD_FOR.as_secs() / 60)).build(k))
                .child(
                    row()
                        .gap(8.0)
                        .child(small(format!("{}  Try now", g::REFRESH), ButtonVariant::Outline).on_press(|s: &mut App| s.send(Cmd::Pause(false))).build(k).key("queue-try"))
                        .child(small(format!("{}  Pause", g::PAUSE), ButtonVariant::Ghost).on_press(|s: &mut App| s.send(Cmd::Pause(true))).build(k).key("queue-pause")),
                ),
        );
    } else if pending > 0 || q.paused {
        let what = match (q.running.is_some(), q.waiting.len()) {
            (true, 0) => "Reading one paper.".to_string(),
            (true, n) => format!("Reading one paper, {n} waiting."),
            (false, n) => format!("{n} waiting."),
        };
        let line = if q.paused { format!("Paused. {what} The paper being read finishes; the rest wait until you resume.") } else { what };
        let toggle = if q.paused {
            small(format!("{}  Resume", g::PLAY), ButtonVariant::Contrast).on_press(|s: &mut App| s.send(Cmd::Pause(false))).build(k).key("queue-resume")
        } else {
            small(format!("{}  Pause", g::PAUSE), ButtonVariant::Outline).on_press(|s: &mut App| s.send(Cmd::Pause(true))).build(k).key("queue-pause")
        };
        body = body.child(row().w_full().gap(12.0).items_center().child(text(line).font(k.ty.ui).color(c.text_muted).wrap().shrink().grow(1.0)).child(toggle));
    }

    // Being read.
    if let Some(r) = &q.running {
        let id = r.id;
        let msg = s.paper(id).map(|p| s.progress_line(p)).unwrap_or_default();
        body = body.child(
            col().w_full().gap(8.0).child(heading("Reading now".into())).child(
                card().child(
                    row()
                        .w_full()
                        .gap(10.0)
                        .items_center()
                        .child(Spinner::new().build(k))
                        .child(
                            col()
                                .gap(4.0)
                                .shrink()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(link(id, k.ty.ui_medium))
                                .child(text(msg).font(k.ty.small).color(c.text_muted).wrap())
                                .child(text(format!("{} · {}, {} effort", duration(r.started.elapsed()), papyrus_core::agent::model_name(&r.model), r.effort)).font(k.ty.small).color(c.text_faint)),
                        )
                        .child(small(format!("{}  Stop", g::STOP), ButtonVariant::Outline).on_press(move |s: &mut App| s.send(Cmd::Stop(id))).build(k).key("queue-stop")),
                ),
            ),
        );
    }

    // Waiting, in order.
    if !q.waiting.is_empty() {
        let mut rows = col().w_full().gap(2.0);
        for (i, &id) in q.waiting.iter().enumerate() {
            let mut r = row()
                .w_full()
                .h(if k.touch_controls() { 48.0 } else { 34.0 })
                .gap(10.0)
                .px(10.0)
                .items_center()
                .radius(k.radius.md)
                .hover_fill(c.layer_01)
                .child(text(format!("{}", i + 1)).font(k.ty.small).color(c.text_faint).w(22.0))
                .child(link(id, k.ty.ui).grow(1.0));
            if i > 0 {
                r = r.child(gbtn(g::ARROW_UP, "Read next", k).on_press(move |s: &mut App| s.send(Cmd::ReadNext(id))));
            }
            rows = rows.child(r.child(gbtn(g::TIMES, "Don't read it", k).on_press(move |s: &mut App| s.send(Cmd::Unqueue(vec![id])))).key(format!("wait-{id}")));
        }
        let all = q.waiting.clone();
        body = body.child(
            col()
                .w_full()
                .gap(8.0)
                .child(row().w_full().items_center().child(heading(format!("Waiting ({})", q.waiting.len()))).child(el_spacer()).child(
                    small("Don't read any of them".into(), ButtonVariant::Ghost).on_press(move |s: &mut App| s.send(Cmd::Unqueue(all.clone()))).build(k).key("queue-clear"),
                ))
                .child(rows)
                .child(text("They go back to Not read yet, to read whenever you like.").font(k.ty.small).color(c.text_faint)),
        );
    }

    // Couldn't be read.
    if !failed.is_empty() {
        let mut rows = col().w_full().gap(6.0);
        for p in &failed {
            let id = p.id;
            let why = p.status_detail.clone().unwrap_or_default();
            rows = rows.child(
                row()
                    .w_full()
                    .gap(10.0)
                    .px(10.0)
                    .py(6.0)
                    .items_center()
                    .child(icon(g::WARN, GLYPH_SMALL, c.danger.icon, k))
                    .child(col().gap(2.0).shrink().grow(1.0).min_w(0.0).child(link(id, k.ty.ui)).child(text(why.lines().next().unwrap_or("").to_owned()).font(k.ty.small).color(c.text_muted).truncate()))
                    .child(small(format!("{}  Try again", g::REFRESH), ButtonVariant::Outline).on_press(move |s: &mut App| s.send(Cmd::Retry(id))).build(k).key(format!("retry-{id}"))),
            );
        }
        body = body.child(col().w_full().gap(8.0).child(heading(format!("Couldn't read ({})", failed.len()))).child(rows));
    }

    // Done this session.
    if !q.done.is_empty() {
        let mut rows = col().w_full().gap(2.0);
        for d in &q.done {
            let (glyph, color, what) = match d.outcome {
                Outcome::Read => (g::CHECK, c.success.icon, "Read"),
                Outcome::Failed => (g::WARN, c.danger.icon, "Failed"),
                Outcome::Stopped => (g::STOP, c.text_faint, "Stopped"),
            };
            rows = rows.child(
                row()
                    .w_full()
                    .h(30.0)
                    .gap(10.0)
                    .px(10.0)
                    .items_center()
                    .child(icon(glyph, GLYPH_SMALL, color, k))
                    .child(link(d.id, k.ty.ui).grow(1.0))
                    .child(text(format!("{what} in {} · {}, {}", duration(d.took), papyrus_core::agent::model_name(&d.model), d.effort)).font(k.ty.small).color(c.text_faint)),
            );
        }
        body = body.child(col().w_full().gap(8.0).child(heading(if s.on_home_base() { "Read earlier".into() } else { "Earlier this session".into() })).child(rows));
    }

    if pending == 0 && failed.is_empty() && q.done.is_empty() {
        body = body.child(text("Nothing to read. Papers you add or ask to have read wait here, and are read one at a time.").font(k.ty.ui).color(c.text_muted).wrap());
    }
    let subtitle = format!("Papers are read one at a time by {}{}.", s.describe_reader(), if s.on_home_base() { "" } else { "; change that in Settings" });
    page(s, "Reading queue", &subtitle, body, k)
}
