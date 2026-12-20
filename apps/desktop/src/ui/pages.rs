//! Full-width pages: ask the library, manage tags, settings.

use crate::state::{App, Filter};
use crate::theme::{chip, g, gbtn, icon, style};
use crate::ui::detail::{markdown, wikilinks};
use crate::ui::list::el_spacer;
use crate::worker::Cmd;
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use papyrus_core::{EFFORTS, MODELS};
use rune_kit::{Button, ButtonVariant, Callout, ControlSize, Kit, SegmentedControl, Spinner, TextArea, TextInput};

fn page(title: &str, subtitle: &str, body: El, k: &Kit) -> El {
    col().grow(1.0).h_full().min_h(0.0).child(
        col().key("page-scroll").w_full().grow(1.0).min_h(0.0).items_center().scroll(ScrollSpec::default()).child(
            col()
                .w_full()
                .max_w(820.0)
                .px(36.0)
                .pt(28.0)
                .pb(40.0)
                .gap(18.0)
                .child(col().gap(6.0).child(text(title.to_owned()).font(style(k.ty.body_medium, 22.0, 650.0)).color(k.c.text_strong)).child(text(subtitle.to_owned()).font(k.ty.ui).color(k.c.text_muted).wrap()))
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
    let mut thread = col().w_full().gap(16.0);
    if s.qa.is_empty() {
        let mut ex = col().gap(6.0).child(text("Try asking").font(k.ty.small_medium).color(c.text_faint));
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
                    .role("button")
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        s.question = TextEdit::new(EXAMPLES[i]);
                        tx.focus("ask-input", false);
                    })
                    .child(icon(g::COMMENTS, 11.0, c.icon_faint, k))
                    .child(text(*e).font(k.ty.ui).color(c.text_muted).wrap().shrink())
                    .key(format!("example-{i}")),
            );
        }
        thread = thread.child(ex);
    }
    for qa in s.qa.iter().rev() {
        let answer: El = match &qa.answer {
            None => row().gap(10.0).items_center().child(Spinner::new().build(k)).child(text("Claude is reading your notes…").font(k.ty.ui).color(c.text_muted)),
            Some(Ok(a)) => markdown(&wikilinks(a, s), k),
            Some(Err(e)) => Callout::danger().title("Couldn't answer").description(e.clone()).build(k),
        };
        thread = thread.child(
            col()
                .w_full()
                .gap(12.0)
                .px(18.0)
                .py(16.0)
                .radius(k.radius.lg)
                .fill(c.layer_01)
                .border(1.0, c.border_weak)
                .child(row().gap(10.0).child(icon(g::COMMENTS, 12.0, c.text_accent, k)).child(text(qa.question.clone()).font(k.ty.ui_medium).color(c.text_base).wrap().shrink().selectable(true)))
                .child(answer)
                .key(format!("qa-{}", qa.id)),
        );
    }
    let composer = row()
        .w_full()
        .gap(8.0)
        .items_end()
        .child(
            TextArea::new(&s.question)
                .placeholder("Ask anything about the papers in your library…")
                .auto_grow(2, 8)
                .width(None)
                .on_edit(|s: &mut App| &mut s.question)
                .on_submit(|s: &mut App, _: &mut Tx| s.ask())
                .build(k)
                .key("ask-input")
                .grow(1.0)
                .shrink(),
        )
        .child(Button::new("Ask").variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).disabled(ready == 0).on_press(|s: &mut App| s.ask()).build(k).key("ask-btn"));
    let subtitle = format!(
        "Claude searches the notes and full texts of your {ready} summarized paper{} and answers with citations you can click. Return sends, Shift+Return adds a line.",
        if ready == 1 { "" } else { "s" }
    );
    page("Ask the library", &subtitle, col().w_full().gap(18.0).child(composer).child(thread), k)
}

pub fn tags(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let mut list = col().w_full().gap(2.0);
    if s.snap.tags.is_empty() {
        list = list.child(text("No tags yet. Claude tags each paper it reads, reusing your existing tags.").font(k.ty.ui).color(c.text_muted));
    }
    for t in &s.snap.tags {
        let tag = t.tag.clone();
        let renaming = s.rename_tag.as_ref().is_some_and(|(r, _)| r == &t.tag);
        let name: El = if renaming {
            let edit = &s.rename_tag.as_ref().unwrap().1;
            TextInput::new(edit)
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
            chip(&format!("#{}", t.tag), c.text_base, c.layer_02, k).hover_fill(c.layer_03).on_press(move |s: &mut App| s.set_filter(Filter::Tag(tag.clone())))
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
                .child(text(format!("{} paper{}", t.count, if t.count == 1 { "" } else { "s" })).font(k.ty.small).color(c.text_faint))
                .child(el_spacer())
                .child(
                    gbtn(g::PENCIL, "Rename or merge", k)
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            s.rename_tag = Some((t1.clone(), TextEdit::new(t1.clone())));
                            tx.focus("rename-tag", false);
                        })
                        .key(format!("rename-{tag}")),
                )
                .child(gbtn(g::TRASH, "Delete tag", k).on_press(move |s: &mut App| s.send(Cmd::DeleteTag(t2.clone()))).key(format!("delete-{tag}")))
                .key(format!("tagrow-{tag}")),
        );
    }
    page("Tags", "Rename a tag onto another to merge them. Every note on disk is updated too.", list, k)
}

pub fn settings(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let field = |label: &str, hint: &str, input: El| col().w_full().gap(6.0).child(text(label.to_owned()).font(k.ty.ui_medium).color(c.text_base)).child(input).child(text(hint.to_owned()).font(k.ty.small).color(c.text_muted).wrap());
    let claude = papyrus_core::agent::find_claude(Some(&s.settings_claude.text));
    let body = col()
        .w_full()
        .gap(20.0)
        .child(field(
            "Model",
            "Opus reads most thoroughly; Sonnet is faster; Haiku is quickest. You can also type a full model id.",
            col()
                .gap(8.0)
                .child(
                    SegmentedControl::new(&["Opus", "Sonnet", "Haiku"], MODELS.iter().position(|m| *m == s.settings_model.text.trim()))
                        .fit()
                        .on_pick(|s: &mut App, i, _: &mut Tx| s.pick_model(MODELS[i.min(2)]))
                        .build(k)
                        .key("set-model-pick"),
                )
                .child(TextInput::new(&s.settings_model).placeholder("opus").on_edit(|s: &mut App| &mut s.settings_model).build(k).key("set-model")),
        ))
        .child(field(
            "Thinking",
            "How hard Claude thinks before writing. Medium is a good balance; high and above read more carefully, take longer, and use more of your plan.",
            SegmentedControl::new(&["Low", "Medium", "High", "XHigh", "Max"], EFFORTS.iter().position(|e| *e == s.settings_effort))
                .fit()
                .on_pick(|s: &mut App, i, _: &mut Tx| s.pick_effort(EFFORTS[i.min(4)]))
                .build(k)
                .key("set-effort"),
        ))
        .child(field(
            "Claude Code executable",
            &match &claude {
                Some(p) => format!("Using {}. Leave empty to find `claude` on your PATH.", p.display()),
                None => "Not found. Install Claude Code, or enter the path to the `claude` executable.".into(),
            },
            TextInput::new(&s.settings_claude).placeholder("found on PATH").on_edit(|s: &mut App| &mut s.settings_claude).build(k).key("set-claude"),
        ))
        .child(field(
            "Contact e-mail for Unpaywall",
            "Unpaywall, the largest index of open-access PDFs, asks API users for an e-mail address. It is sent only to Unpaywall. Leave empty to skip it; Europe PMC, arXiv and bioRxiv are still tried.",
            TextInput::new(&s.settings_email).placeholder("you@university.edu").on_edit(|s: &mut App| &mut s.settings_email).build(k).key("set-email"),
        ))
        .child(Button::new("Save settings").variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).on_press(|s: &mut App| s.save_settings()).build(k).key("save-settings").self_start())
        .child(rune::el().w_full().h(1.0).fill(c.border_weak))
        .child(field(
            "Library folder",
            &format!(
                "Now open: {}. PDFs go in pdfs/, one Markdown note per paper in notes/ (open the folder as an Obsidian vault), the extracted full text in text/, and the index in .papyrus/. A new folder takes effect after a restart. Settings are kept in {}.",
                s.root.display(),
                papyrus_core::config_path().display()
            ),
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(TextInput::new(&s.settings_library).placeholder("~/Papyrus").on_edit(|s: &mut App| &mut s.settings_library).on_submit(|s: &mut App, _: &mut Tx| s.save_settings()).build(k).key("set-library").shrink())
                .child(Button::new(format!("{} Open", g::FOLDER_OPEN)).variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(|s: &mut App, tx: &mut Tx| { let _ = tx.open_path(&s.root); }).build(k).key("open-root")),
        ));
    page("Settings", "Papyrus reads papers with Claude Code, using your own Claude login.", body, k)
}
