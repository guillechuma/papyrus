//! Full-width pages: ask the library, new papers, a comparison, tags, settings.

use crate::state::{App, Filter, Page};
use crate::theme::{ago, chip, g, gbtn, icon, style};
use crate::ui::detail::{markdown, wikilinks, wikilinks_short};
use crate::ui::list::el_spacer;
use crate::worker::Cmd;
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use papyrus_core::{EFFORTS, Harness, MODELS};
use rune_kit::{Button, ButtonVariant, Callout, ControlSize, Kit, SegmentedControl, Spinner, TextArea, TextInput};

fn page(s: &App, title: &str, subtitle: &str, body: El, k: &Kit) -> El {
    // On a phone the bar above says the title.
    let compact = s.compact.get();
    let mut head = col().gap(6.0);
    if !compact {
        head = head.child(text(title.to_owned()).font(style(k.ty.body_medium, 22.0, 650.0)).color(k.c.text_strong));
    }
    col().grow(1.0).h_full().min_h(0.0).child(
        col().key("page-scroll").w_full().grow(1.0).min_h(0.0).items_center().scroll(ScrollSpec::default()).child(
            col()
                .w_full()
                .max_w(820.0)
                .px(if compact { 18.0 } else { 36.0 })
                .pt(if compact { 16.0 } else { 28.0 })
                .pb(40.0)
                .gap(18.0)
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
            None => row().gap(10.0).items_center().child(Spinner::new().build(k)).child(text(format!("{} is reading your notes…", s.reader())).font(k.ty.ui).color(c.text_muted)),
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
        "{} searches the notes and full texts of your {ready} summarized paper{} and answers with citations you can {}",
        s.reader(),
        if ready == 1 { "" } else { "s" },
        if k.touch_controls() { "open." } else { "click. Return sends, Shift+Return adds a line." }
    );
    page(s, "Ask the library", &subtitle, col().w_full().gap(18.0).child(composer).child(thread), k)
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
                .child(text(if s.compact.get() { t.count.to_string() } else { format!("{} paper{}", t.count, if t.count == 1 { "" } else { "s" }) }).font(k.ty.small).color(c.text_faint))
                .child(el_spacer())
                .child(
                    gbtn(g::PENCIL, "Rename or merge", k)
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            s.rename_tag = Some((t1.clone(), TextEdit::new(t1.clone())));
                            tx.focus("rename-tag", false);
                        })
                        .key(format!("rename-{tag}")),
                )
                .child(gbtn(g::TRASH, "Delete tag", k).on_press(move |s: &mut App| s.remove(crate::undo::Undoable::Tag(t2.clone()), format!("Deleted the tag #{t2}"))).key(format!("delete-{tag}")))
                .key(format!("tagrow-{tag}")),
        );
    }
    page(s, "Tags", "Rename a tag onto another to merge them. Every note on disk is updated too.", list, k)
}

pub fn settings(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let field = |label: &str, hint: &str, input: El| field(label, hint, input, k);
    let base = home_base_field(s, k);
    let body = if s.on_home_base() { col().w_full().gap(20.0).child(base).key("settings-synced") } else { reader_fields(s, k).child(base).key("settings-alone") };
    let body = body
        .child(Button::new("Save settings").variant(ButtonVariant::Contrast).control_size(ControlSize::Regular).on_press(|s: &mut App| s.save_home_base()).build(k).key("save-settings").self_start())
        .children(s.on_home_base().then(|| kept_files_field(s, k)))
        .child(rune::el().w_full().h(1.0).fill(c.border_weak));
    let body = if crate::phone::MOBILE { body } else { folder_fields(s, body, k) };
    let body = body.child(field(
        "Your library's access (optional)",
        if crate::phone::MOBILE {
            "For papers with no open-access copy. Paste your university library's proxy link (in its off-campus access help; EZproxy's ends in login?url=). A paper that needs its PDF then gets a button that opens it through your library. Share the PDF to Papyrus from there and it goes to its paper."
        } else {
            "For papers with no open-access copy. Paste your university library's proxy link (in its off-campus access help; EZproxy's ends in login?url=). A paper that needs its PDF then gets a button that opens it through your library. Save the PDF to the inbox, or drop it on the window, and it goes to its paper."
        },
        TextInput::new(&s.settings_proxy)
            .placeholder("https://login.ezproxy.yourlibrary.edu/login?url=")
            .on_edit(|s: &mut App| &mut s.settings_proxy)
            .on_submit(|s: &mut App, _: &mut Tx| s.save_settings())
            .on_blur(|s: &mut App, _: &mut Tx| {
                if s.settings_proxy.text.trim() != s.snap.config.library_proxy {
                    s.save_settings();
                }
            })
            .build(k)
            .key("set-proxy"),
    ));
    let personal = s.export_personal;
    let n = s.snap.papers.len();
    let body = body.child(rune::el().w_full().h(1.0).fill(c.border_weak)).child(field(
        "Export and import",
        "An export is one .papyrus file with your papers, their readings, tags, collections, links, PDFs and extracted text. Importing one (or dropping it on the window) merges it into this library: papers already here gain what the file adds and nothing is overwritten; new papers arrive already read. To export some papers only, use the button above the paper list or a paper's ⋯ menu.\n\nComing from Zotero, Mendeley or EndNote? Export your library there as BibTeX or RIS, with files, and import it here. PDFs are taken from the paths in the file, and papers without one are fetched by DOI. Each new paper is then read, which takes a while for a large library.",
        col()
            .w_full()
            .gap(10.0)
            .child(
                rune_kit::Checkbox::new(personal)
                    .label(if s.compact.get() { "Include what is mine" } else { "Include my notes, highlights, stars and reading status" })
                    .description(if s.compact.get() { "Notes, highlights, stars and reading status. Leave this off to share papers and readings only." } else { "Leave this off to share papers and readings only." })
                    .on_toggle(|s: &mut App| s.export_personal = !s.export_personal)
                    .build(k)
                    .key("export-personal"),
            )
            .child(
                row()
                    .gap(8.0)
                    .items_center()
                    .child(
                        Button::new(format!("{} Export the library…", g::DOWNLOAD))
                            .variant(ButtonVariant::Outline)
                            .control_size(ControlSize::Small)
                            .disabled(n == 0)
                            .on_press(|s: &mut App, tx: &mut Tx| s.export(None, "Papyrus library", tx))
                            .build(k)
                            .key("export-library"),
                    )
                    .child(
                        Button::new(format!("{} Import…", g::UPLOAD))
                            .variant(ButtonVariant::Outline)
                            .control_size(ControlSize::Small)
                            .on_press(|s: &mut App, tx: &mut Tx| s.import_dialog(tx))
                            .build(k)
                            .key("import-file"),
                    )
                    .child(text(format!("{n} paper{}", if n == 1 { "" } else { "s" })).font(k.ty.small).color(c.text_faint)),
            ),
    ));
    let intro = match s.snap.config.harness() {
        _ if s.on_home_base() => "This library syncs with a home base, which reads the papers.",
        Harness::Claude => "Papyrus reads papers with Claude Code, using your own Claude login.",
        Harness::Pi => "Papyrus reads papers with pi, using the models you have signed in to in pi.",
    };
    page(s, "Settings", intro, body, k)
}

/// The library's folder, and those new PDFs are taken from: a computer's concern.
fn folder_fields(s: &App, body: El, k: &Kit) -> El {
    let field = |label: &str, hint: &str, input: El| field(label, hint, input, k);
    let body = body
        .child(field(
            "Library folder",
            &format!(
                "Now open: {}. PDFs go in pdfs/, new ones can be dropped in inbox/, one Markdown note per paper in notes/ (open the folder as an Obsidian vault), the extracted full text in text/, and the index in .papyrus/. A new folder takes effect after a restart. Settings are kept in {}.",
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
    let inbox = s.root.join("inbox");
    let body = body.child(field(
        "Inbox",
        &format!(
            "PDFs saved in {} are added, read, and then moved out of it: the library keeps its copy in pdfs/, so nothing is stored twice. Point your browser's downloads for papers here, or drag files in.",
            inbox.display()
        ),
        Button::new(format!("{} Open the inbox", g::FOLDER_OPEN))
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Small)
            .on_press(move |_: &mut App, tx: &mut Tx| {
                let _ = std::fs::create_dir_all(&inbox);
                let _ = tx.open_path(&inbox);
            })
            .build(k)
            .key("open-inbox")
            .self_start(),
    ));
    body.child(field(
        "Watch folder (optional)",
        "Also take in PDFs from a folder of your own. Papyrus only copies from it and never deletes there, so it suits a folder like Downloads that holds other files too. Each file is taken in once; a PDF already in the library is skipped. Leave empty to turn it off.",
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(TextInput::new(&s.settings_watch).placeholder("~/Downloads/papers").on_edit(|s: &mut App| &mut s.settings_watch).on_submit(|s: &mut App, _: &mut Tx| s.save_settings()).build(k).key("set-watch").shrink())
            .child(
                Button::new(format!("{} Choose…", g::FOLDER_OPEN))
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Small)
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
    ))
}

/// A setting: its name, its control, and what it does.
fn field(label: &str, hint: &str, input: El, k: &Kit) -> El {
    col().w_full().gap(6.0).child(text(label.to_owned()).font(k.ty.ui_medium).color(k.c.text_base)).child(input).child(text(hint.to_owned()).font(k.ty.small).color(k.c.text_muted).wrap())
}

/// The home base this copy syncs with, and how it stands.
fn home_base_field(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let input = TextInput::new(&s.settings_home).placeholder("none: this library stands alone").on_edit(|s: &mut App| &mut s.settings_home).on_submit(|s: &mut App, _: &mut Tx| s.save_home_base()).build(k).key("set-home");
    let el = if crate::phone::MOBILE {
        field("Home base", "The Tailscale name of the computer that holds the library and reads the papers, running `papyrus-cli serve`. This device keeps a copy that syncs with it.", input, k)
    } else {
        field(
            "Home base (optional)",
            "An always-on computer that holds the library and reads the papers, running `papyrus-cli serve`. Enter its Tailscale name. This device then keeps a copy that syncs with it: papers you add are read there, and your edits go there, waiting here while it can't be reached. The first time, this library's papers are added to the home base's. Leave empty to read papers on this device.",
            input,
            k,
        )
    };
    if !s.on_home_base() {
        return el;
    }
    let h = &s.home;
    let status = match &h.error {
        Some(e) => Callout::warning().title(if h.reached { "The last sync failed" } else { "Can't reach the home base" }).description(format!("{e}\n{}. Papyrus keeps trying.", crate::home::synced(h))).build(k),
        None if h.reached => {
            let papers = h.status.papers;
            Callout::success()
                .title("Connected")
                .description(format!("{papers} paper{}, read with {}. {}. The home base's own settings choose the reader.", if papers == 1 { "" } else { "s" }, h.status.reader, crate::home::synced(h)))
                .build(k)
        }
        None => row().gap(8.0).items_center().child(Spinner::new().build(k)).child(text("Connecting…").font(k.ty.small).color(c.text_muted)),
    };
    el.child(status.key("home-status"))
}

/// Whether this device keeps every PDF and figure the home base has.
fn kept_files_field(s: &App, k: &Kit) -> El {
    rune_kit::Checkbox::new(s.snap.config.keeps_all_files())
        .label("Keep every PDF and figure on this device")
        .description("When off, those of papers you are reading, have starred or added lately are kept, and the rest come from the home base when you open them. Readings, notes and texts are always here.")
        .on_toggle(|s: &mut App| {
            s.snap.config.keep_files = if s.snap.config.keeps_all_files() { "some" } else { "all" }.into();
            s.save_settings();
        })
        .build(k)
        .key("keep-files")
}

/// What reads papers on this device, when no home base does.
fn reader_fields(s: &App, k: &Kit) -> El {
    let field = |label: &str, hint: &str, input: El| field(label, hint, input, k);
    let harness = s.snap.config.harness();
    let reader = harness.name();
    let mut body = col().w_full().gap(20.0).child(field(
        "Reader",
        "The program that reads your papers and answers questions, using your own login in it. Claude Code reads with Claude; pi reads with whichever model pi is signed in to.",
        SegmentedControl::new(&["Claude Code", "pi"], Harness::ALL.iter().position(|h| *h == harness))
            .fit()
            .on_pick(|s: &mut App, i, _: &mut Tx| s.pick_harness(Harness::ALL[i.min(1)]))
            .build(k)
            .key("set-harness"),
    ));
    if harness == Harness::Pi {
        body = body.child(text("Papyrus can't keep pi to the library's own files: a PDF with hidden instructions could try to have it open others. It keeps Claude Code to them.").font(k.ty.small).color(k.c.text_muted).wrap().key("pi-files"));
    }
    body = match harness {
        Harness::Claude => body.child(field(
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
        )),
        Harness::Pi => body.child(field(
            "Model",
            "As pi names it: provider/model, or a pattern pi matches (`pi --list-models` lists yours). Leave empty to use the default model set in pi.",
            TextInput::new(&s.settings_pi_model).placeholder("pi's default model").on_edit(|s: &mut App| &mut s.settings_pi_model).on_submit(|s: &mut App, _: &mut Tx| s.save_settings()).build(k).key("set-pi-model"),
        )),
    };
    body = body
        .child(field(
            "Thinking",
            &format!("How hard {reader} thinks before writing. Medium is a good balance; high and above read more carefully, take longer, and use more of your plan."),
            SegmentedControl::new(&["Low", "Medium", "High", "XHigh", "Max"], EFFORTS.iter().position(|e| *e == s.settings_effort))
                .fit()
                .on_pick(|s: &mut App, i, _: &mut Tx| s.pick_effort(EFFORTS[i.min(4)]))
                .build(k)
                .key("set-effort"),
        ))
        .child(
            rune_kit::Checkbox::new(s.snap.config.show_figures)
                .label(format!("Let {reader} look at the figures"))
                .description(format!("{reader} sees the figures as images while it reads, not only their captions, so results shown in plots make it into the digest. Takes longer and uses more of your plan."))
                .on_toggle(|s: &mut App| {
                    s.snap.config.show_figures = !s.snap.config.show_figures;
                    s.save_settings();
                })
                .build(k)
                .key("set-show-figures"),
        );
    body = match harness {
        Harness::Claude => {
            let found = papyrus_core::agent::find_harness(Harness::Claude, Some(&s.settings_claude.text));
            body.child(field(
                "Claude Code executable",
                &match &found {
                    Some(p) => format!("Using {}. Leave empty to find `claude` on your PATH.", p.display()),
                    None => "Not found. Install Claude Code, or enter the path to the `claude` executable.".into(),
                },
                TextInput::new(&s.settings_claude).placeholder("found on PATH").on_edit(|s: &mut App| &mut s.settings_claude).build(k).key("set-claude"),
            ))
        }
        Harness::Pi => {
            let found = papyrus_core::agent::find_harness(Harness::Pi, Some(&s.settings_pi_path.text));
            body.child(field(
                "pi executable",
                &match &found {
                    Some(p) => format!("Using {}. Leave empty to find `pi` on your PATH.", p.display()),
                    None => "Not found. Install pi, or enter the path to the `pi` executable.".into(),
                },
                TextInput::new(&s.settings_pi_path).placeholder("found on PATH").on_edit(|s: &mut App| &mut s.settings_pi_path).build(k).key("set-pi-path"),
            ))
        }
    };
    body
        .child(field(
            "Contact e-mail for Unpaywall",
            "Unpaywall, the largest index of open-access PDFs, asks API users for an e-mail address. It is sent only to Unpaywall. Leave empty to skip it; arXiv, bioRxiv, OpenAlex, Semantic Scholar, the publisher and Europe PMC are still tried.",
            TextInput::new(&s.settings_email).placeholder("you@university.edu").on_edit(|s: &mut App| &mut s.settings_email).build(k).key("set-email"),
        ))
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
            chip(&format!("{} Clear", g::TIMES), c.text_muted, rune::Color::TRANSPARENT, k).border(1.0, c.border_weak).role("button").on_press(|s: &mut App| s.feed_subject = None).key("subject-clear"),
        );
    } else {
        sources = sources.child(text("in").font(k.ty.small).color(c.text_muted));
    }
    // Or a whole bioRxiv subject: a searchable list that scrolls, so it fits any window.
    let options: Vec<rune_kit::ComboboxOption> = subjects.iter().map(|sub| rune_kit::ComboboxOption::new(*sub, papyrus_core::fetch::subject_label(sub))).collect();
    let menu = rune_kit::Combobox::new("subject-menu", &s.subject_combo, &options, |s: &mut App| &mut s.subject_combo)
        .label("bioRxiv subject")
        .trigger(chip(&format!("{} bioRxiv subject…", g::FOLDER), c.text_muted, rune::Color::TRANSPARENT, k).border(1.0, c.border_weak).hover_fill(c.layer_01).key("subject-btn"))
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
            chip(&format!("{} {label}", if on { g::CHECK_SQUARE } else { g::SQUARE_O }), if on { c.text_base } else { c.text_muted }, if on { c.layer_02 } else { rune::Color::TRANSPARENT }, k)
                .border(1.0, c.border_weak)
                .role("checkbox")
                .checked(on)
                .label(*label)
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
                        TextInput::new(&s.feed_query)
                            .placeholder(if s.feed_subject.is_some() { "Optional words to narrow it, e.g. single cell" } else { "Follow a topic, e.g. spatial transcriptomics deconvolution" })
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
            .child(sources.child(menu.build(k, layer))),
    );

    // Suggestions: the library's main tags not followed yet.
    if s.snap.feeds.len() < 8 {
        let followed: Vec<String> = s.snap.feeds.iter().map(|f| f.query.to_lowercase()).collect();
        let sugg: Vec<String> = s.snap.tags.iter().map(|t| t.tag.replace('-', " ")).filter(|t| !followed.contains(t)).take(6).collect();
        if !sugg.is_empty() {
            let mut r = row().w_full().gap(6.0).flex_wrap().items_center().child(text("From your tags:").font(k.ty.small).color(c.text_faint));
            for t in sugg {
                let q = t.clone();
                r = r.child(chip(&format!("{} {t}", g::PLUS), c.text_muted, rune::Color::TRANSPARENT, k).border(1.0, c.border_weak).hover_fill(c.layer_01).role("button").on_press(move |s: &mut App| s.follow(&q)).key(format!("sugg-{t}")));
            }
            body = body.child(r);
        }
    }

    // Followed topics.
    if !s.snap.feeds.is_empty() {
        let mut r = row().w_full().gap(6.0).flex_wrap().items_center();
        let all = s.feed_only.is_none();
        r = r.child(chip("All", if all { c.text_base } else { c.text_muted }, if all { c.layer_02 } else { rune::Color::TRANSPARENT }, k).border(1.0, c.border_weak).role("button").on_press(|s: &mut App| s.feed_only = None).key("feed-all"));
        for f in &s.snap.feeds {
            let id = f.id;
            let on = s.feed_only == Some(id);
            let label = if f.unseen > 0 { format!("{} {}  {}", g::RSS, f.query, f.unseen) } else { format!("{} {}", g::RSS, f.query) };
            let checked = f.checked_at.map(|t| format!("checked {}", ago(t))).unwrap_or_else(|| "not checked yet".into());
            let query = f.query.clone();
            let x = text(g::TIMES).font(style(k.ty.ui, 9.0, 400.0)).color(c.text_faint).help("Stop following").role("button").label(format!("Stop following {}", f.query)).on_press(move |s: &mut App| {
                s.remove(crate::undo::Undoable::Feed(id), format!("Stopped following “{query}”"));
                if s.feed_only == Some(id) {
                    s.feed_only = None;
                }
            });
            r = r.child(
                chip(&label, if on { c.text_base } else { c.text_muted }, if on { c.layer_02 } else { rune::Color::TRANSPARENT }, k)
                    .border(1.0, c.border_weak)
                    .hover_fill(c.layer_01)
                    .help(format!("{}; {checked}", f.sources.join(", ")))
                    .on_press(move |s: &mut App| s.feed_only = if on { None } else { Some(id) })
                    .child(x)
                    .key(format!("feed-{id}")),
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
        if s.unseen_feed_items() > 0 {
            r = r.child(Button::new("Mark all seen").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut App| s.send(Cmd::MarkFeedsSeen)).build(k).key("feed-seen"));
        }
        body = body.child(r);
    }

    // Papers found.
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
        let mut card = col().w_full().gap(6.0).px(16.0).py(14.0).radius(k.radius.md).fill(c.layer_01).border(border.0, border.1);
        let mut head = row().w_full().gap(8.0);
        if !it.seen {
            head = head.child(rune::el().w(7.0).h(7.0).radius(4.0).fill(c.text_accent).mt(6.0));
        }
        head = head.child(text(it.title.clone()).font(style(k.ty.ui_medium, 13.5, 600.0)).color(c.text_base).wrap().selectable(true).shrink().grow(1.0));
        card = card
            .child(head)
            .child(text(it.authors.clone()).font(k.ty.small).color(c.text_muted).truncate())
            .child(text(format!("{}, {}", it.source, short_date(&it.date))).font(k.ty.small).color(c.text_faint));
        if !it.abstract_.is_empty() {
            card = card.child(text(it.abstract_.trim_start_matches("Abstract").trim_start().to_owned()).font(k.ty.small).color(c.text_muted).wrap().max_lines(4).selectable(true));
        }
        card = card.child(
            row()
                .w_full()
                .gap(6.0)
                .mt(4.0)
                .child(
                    Button::new(format!("{} Add to library", g::PLUS))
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
    page(s, "New papers", "Recent papers on the topics you follow. Add what's worth reading.", body, k)
}

/// The latest comparison.
pub fn compare(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let Some(run) = &s.compare else {
        let body = col().w_full().gap(10.0).child(text("Click the columns button above the paper list, pick two or more read papers, and press Compare.").font(k.ty.ui).color(c.text_muted).wrap()).child(
            Button::new(format!("{} Pick papers", g::COLUMNS))
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Regular)
                .on_press(|s: &mut App| {
                    s.go(Page::Library);
                    s.compare_mode = true;
                })
                .build(k)
                .self_start(),
        );
        return page(s, "Compare", "Papers side by side: designs, data, results, where they agree and disagree.", body, k);
    };
    let mut chips = row().w_full().gap(6.0).flex_wrap().items_center();
    for id in &run.ids {
        if let Some(p) = s.paper(*id) {
            let key = p.key.clone();
            chips = chips.child(chip(&p.key, c.text_base, c.layer_02, k).hover_fill(c.layer_03).help(p.display_title().to_owned()).role("link").on_press(move |s: &mut App| s.open_key(&key)));
        }
    }
    if !run.focus.is_empty() {
        chips = chips.child(text(format!("focus: {}", run.focus)).font(k.ty.small).color(c.text_muted));
    }
    let mut body = col().w_full().gap(16.0).child(chips);
    match &run.result {
        None => {
            body = body.child(
                row()
                    .gap(10.0)
                    .items_center()
                    .px(14.0)
                    .py(12.0)
                    .radius(k.radius.md)
                    .fill(c.layer_01)
                    .child(Spinner::new().build(k))
                    .child(text(format!("{} is reading the {} papers and comparing them. This takes a minute or two.", s.reader(), run.ids.len())).font(k.ty.ui).color(c.text_muted).wrap().shrink()),
            );
        }
        Some(Err(e)) => body = body.child(Callout::danger().title("Couldn't compare").description(e.clone()).build(k)),
        Some(Ok((md, path))) => {
            let path = path.clone();
            let copy = md.clone();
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
                        .child(gbtn(g::FILE_TEXT, "Open the saved file", k).on_press(move |_: &mut App, tx: &mut Tx| { let _ = tx.open_path(&path); })),
                )
                .child(markdown(&wikilinks_short(md, s), k).key("compare-md"));
        }
    }
    page(s, "Compare", "Papers side by side: designs, data, results, where they agree and disagree.", body, k)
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
        text(title(id)).font(font).color(c.text_base).truncate().shrink().min_w(0.0).cursor(rune::Cursor::Pointer).on_press(move |s: &mut App| {
            s.set_filter(Filter::All);
            s.open_paper_from(id, Page::Queue);
        })
    };
    let heading = |label: String| text(label).font(k.ty.small_medium).color(c.text_faint);
    let small = |label: String, variant: ButtonVariant| Button::new(label).variant(variant).control_size(ControlSize::Small);
    let card = || col().w_full().gap(8.0).px(16.0).py(14.0).radius(k.radius.lg).fill(c.layer_01).border(1.0, c.border_weak);
    let failed: Vec<&papyrus_core::Paper> = s.snap.papers.iter().filter(|p| p.status == papyrus_core::Status::Failed).collect();
    let mut body = col().w_full().gap(22.0);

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
                rows = rows.child(row().w_full().gap(10.0).px(10.0).items_center().child(icon(g::UPLOAD, 10.0, c.icon_faint, k)).child(text(line.clone()).font(k.ty.ui).color(c.text_muted).truncate().shrink()).key(format!("sending-{i}")));
            }
            if h.waiting.len() > SHOWN {
                rows = rows.child(text(format!("and {} more", h.waiting.len() - SHOWN)).font(k.ty.small).color(c.text_faint).px(10.0));
            }
            body = body.child(col().w_full().gap(8.0).child(heading(format!("Waiting to be sent  {}", h.waiting.len()))).child(rows));
        }
    }

    // Pause or go on.
    let pending = q.waiting.len() + usize::from(q.running.is_some());
    if pending > 0 || q.paused {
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
                                .gap(3.0)
                                .shrink()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(link(id, k.ty.ui_medium))
                                .child(text(msg).font(k.ty.small).color(c.text_muted).wrap())
                                .child(text(format!("{} · {}, {} effort", duration(r.started.elapsed()), r.model, r.effort)).font(k.ty.small).color(c.text_faint)),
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
                .child(row().w_full().items_center().child(heading(format!("Waiting  {}", q.waiting.len()))).child(el_spacer()).child(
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
                    .child(icon(g::WARN, 11.0, c.danger.icon, k))
                    .child(col().gap(2.0).shrink().grow(1.0).min_w(0.0).child(link(id, k.ty.ui)).child(text(why.lines().next().unwrap_or("").to_owned()).font(k.ty.small).color(c.text_muted).truncate()))
                    .child(small(format!("{}  Try again", g::REFRESH), ButtonVariant::Outline).on_press(move |s: &mut App| s.send(Cmd::Retry(id))).build(k).key(format!("retry-{id}"))),
            );
        }
        body = body.child(col().w_full().gap(8.0).child(heading(format!("Couldn't read  {}", failed.len()))).child(rows));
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
                    .child(icon(glyph, 10.0, color, k))
                    .child(link(d.id, k.ty.ui).grow(1.0))
                    .child(text(format!("{what} in {} · {}, {}", duration(d.took), d.model, d.effort)).font(k.ty.small).color(c.text_faint)),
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
