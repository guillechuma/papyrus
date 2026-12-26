# Papyrus

A scientific paper reader, summarizer and knowledge base, for the Mac and iPhone. Give it a DOI, an
arXiv id, a link or a PDF. Claude reads the paper and files a structured digest: a one-sentence
summary, key findings with their evidence and page, methods, links to its code and data, statistics, limitations, key
equations and a glossary. It tags the paper and links it to related ones in your library.

![A paper open in Papyrus](docs/papyrus.png)

Your library lives in a folder of your own, as Markdown notes and PDFs that also open in Obsidian.
Storage is local; reading isn't necessarily local. Your configured AI reader receives paper text,
tags, library catalog entries and optionally figures. Ask and Compare can read your notes and full
texts. Check your model provider's data policy before using confidential material.

## Start

You need:

- A Mac with [Rust](https://rustup.rs) and the Xcode command line tools (`xcode-select --install`).
  It is written to run on Linux and Windows too, but is used and tested on macOS.
- [Claude Code](https://claude.com/claude-code), logged in (run `claude` once), or
  [pi](https://pi.dev) or [Codex](https://developers.openai.com/codex). Papyrus uses your own login; there is no API key to set.

Then:

1. Run `scripts/install-macos.sh`. It builds Papyrus and puts it in `~/Applications`, and installs
   `papyrus-cli`.
2. Open Papyrus and type a paper's title, paste a DOI or a link, or drop a PDF on the window. The reading
   takes a minute or more, and its digest appears when it is done.
3. In Settings, add a contact e-mail: it lets Papyrus ask Unpaywall for free copies of papers.
4. Press **?** to see the keys, and **⌘P** to go to anything.

To read on several devices, see [Home base](#home-base) and [iPhone and iPad](#iphone-and-ipad).

## What it does

- **Reading status.** Mark papers to read, reading or read, and filter by status in the sidebar or with the list's filter button.
- **Read it again.** Re-read a paper with another model or thinking level. Papyrus reuses the
  saved text, and earlier readings are kept so you can restore one.
- **Dark pages.** While the app is dark, PDF pages can be too (`d`, or the moon over the PDF): light text
  on dark paper, with photos as they are. The PDF isn't changed.
- **Find in the PDF.** On the PDF tab, press ⌘F (on a phone, ⋯ and *Find in the PDF…*) to find words
  in the paper, also where a line break splits them. ⌘G and ⌘⇧G step through the places.
- **Back in the PDF.** After following a link or a page reference in a PDF, press ⌘[ or the arrow over it
  to return to where you were, and ⌘] to go forward again. Links to the web open in your browser.
- **Ask.** Press ⌘K to ask a question across your library; the answer cites the papers. You can ask
  follow-ups. Each conversation is saved to `answers/`, and the Ask page lists them, to open, go on
  with or delete. Like comparisons, they stay on the device that asked.
- **BibTeX.** Copy a paper's entry with ⇧Y, or run `papyrus-cli bib` for the whole library.
- **Citations.** Each paper's reference list comes from Crossref. References already in your
  library are linked both ways ("cites" and "cited by", also in the notes), and the others can
  be added with one click.
- **Highlights.** Select text in the PDF and press H to save a highlight with a comment. Highlights
  go into the paper's note and are included in search.
- **Compare.** Select papers in the list with the checkbox button, optionally give a focus, and get
  a side-by-side comparison table, saved to `comparisons/`. Another focus makes another file. The
  Compare page lists the saved ones, to open or delete.
- **Remove.** Right-click a paper in the list (on a phone, hold a finger on it) to remove it, star it
  or mark it as read. To remove several, select them with the checkbox button. A paper goes with its
  PDF, reading, notes and figures, from the home base and every device; backups made before still
  have it.
- **Find a paper.** Type a title, or some words of it and an author, in the box above the list:
  the matches show there, and one click adds the paper. A DOI, an arXiv id or a link (a
  publisher's page, PubMed, PMC) is added straight away.
- **Duplicates.** A paper you have already is not added again, whether it comes as a DOI, a link or
  another copy of its PDF. A preprint and its published version are both kept, and each tells you
  of the other, so you can remove one.
- **Following.** Follow topics to get recent papers from arXiv, bioRxiv/medRxiv (via Europe PMC)
  and, optionally, PubMed, or follow everything new in a bioRxiv subject (Genomics,
  Neuroscience…), narrowed by words if you like. Checked every six hours.
- **Figures.** Each paper's figures are cut from its PDF as images with their captions: on the
  Figures tab (click one, or press Z, to see it filling the window: zoom with ⌘+ and ⌘−, step
  through them with ← →) and embedded in the Obsidian note. Turn on "Let Claude
  look at the figures" in Settings and Claude reads the plots too, not only the text.
- **Previews.** Rest the pointer on a page reference such as `p. 6` to see that page, or on a
  `[[paper]]` link to see the paper's title and TL;DR.
- **Search marks.** The words you search for are marked in the list and in the paper; on New
  papers, the words of the topic that found each paper are marked.
- **Notifications.** When Claude finishes reading a paper while you are in another app, the
  system tells you; click it to open the paper.
- **Picks up where you left off.** The paper, its tab, how far down you were and the PDF page
  come back when you reopen Papyrus.
- **Undo.** Removing papers, a tag, a collection, a highlight, a comparison, a topic or a new paper can be
  undone for a few seconds (⌘Z or the Undo button in the status bar).
- **Inbox.** Save PDFs into `inbox/` inside the library (point your browser's downloads for
  papers there). They are added, read and moved out of the inbox, so nothing is stored twice.
  A PDF already in the library is recognized and skipped; one that fails stays in the inbox.
- **Watch folder (optional).** Also take in PDFs from a folder of your own, such as Downloads.
  Papyrus only copies from it and never deletes anything there.
- **Export and import.** Export the whole library, the papers in the list, or one paper as a
  single `.papyrus` file: papers, Claude's readings (and earlier ones), tags, collections,
  links, PDFs and extracted text, plus, unless you untick it in Settings, your notes,
  highlights, stars and reading status. The whole library's file also has your followed topics,
  comparisons and empty collections. Importing one (Settings, or drop it on the window)
  merges it: papers already in the library gain what the file adds and nothing is
  overwritten; new papers arrive already read, so no Claude time is spent on them again.
- **Coming from Zotero, Mendeley or EndNote.** Import a BibTeX (`.bib`) or RIS (`.ris`) export.
  PDFs come from the file paths in it when they are on this computer, otherwise they are
  fetched by DOI or arXiv id. Keywords become tags. Papers already in the library only gain
  tags, and an entry that can't be read is named without stopping the others. Imported papers are marked **Not read yet**: Claude reads one when you press
  *Read with Claude* on it, or all of them with *Read all* in the sidebar's "Needs attention"
  view. An import never spends Claude time on its own.
- **Reading queue.** Papers are read one at a time. The queue's page (click
  the status bar, or press G then Q) shows the paper being read, how long it has taken and with
  which model, and the papers waiting. Pause the queue, stop a reading, read a paper next, or
  take papers out (they go back to Not read yet). When your Claude plan's limit is reached, the
  papers wait: the queue says so, tries again every 15 minutes, and goes on by itself. Papers that couldn't be read are listed with
  Try again, and the readings finished this session with their times.
- **Page references.** Claude cites the PDF page for each finding, number and claim, as
  (p. 5). Click one to open the PDF at that page; in the Obsidian note it links into the PDF.
  Pages outside the PDF are dropped. On new readings, **Source text** under a key finding
  is a short excerpt matched word for word against the extracted text on the first cited
  evidence page, ignoring whitespace. An excerpt can be absent, for example for a plot.
  This checks the quotation, not whether the interpretation is correct. Open the page to judge it.
- **Window layout.** The sidebar folds away as space gets tight (⌘⇧B toggles it). In a narrow
  window, opening a paper replaces the list. Use the back arrow or Esc to return to your place.
  Hover over a paper in the list to see its full title.
- **Paper sections.** On phones and in tight panes, Overview, PDF and Notes stay visible.
  More opens Methods, Results, Figures and Related. When one is selected, its name replaces More.
- **Focus mode.** Press F or Enter (or the expand button) to show the open paper alone, filling the
  window, with nothing around it; Esc returns to the previous layout.

The look is a lab notebook: blue-black ink on cool paper (pale ink on a dark desk at night).
Highlighter yellow marks only what matters: each paper's one-sentence summary and your own
highlights.

Built with [Rune](https://github.com/anomalyco/rune). PDFs are read and shown with
[Darkline](https://github.com/anomalyco/darkline). Titles, controls, tables and code use Open Mono.
In **Settings → Fonts → Prose**, choose IBM Plex Sans (the default) or Open Mono for readings,
answers and notes. The choice is local to this device and doesn't change PDFs or Markdown files.

## From a terminal, and for agents

`papyrus-cli` does what the app does, on the same library: list, search and read papers and their
text, find and add them, ask and compare, tag, take notes, highlight, remove.
`papyrus-cli --help` lists the commands.

```sh
papyrus-cli find "attention is all you need"
papyrus-cli add 10.48550/arXiv.1706.03762 --wait    # until it has been read
papyrus-cli text --find "positional encoding"       # in the papers' own text, with the page
papyrus-cli show vaswani2017attention --json
```

Every command takes `--json`, and the exit status tells a mistake from a paper that isn't there or
a home base that can't be reached. Deletions need `--yes`.

To teach Claude Code, or another agent that takes skills, to use it:

```sh
mkdir -p ~/.claude/skills/papyrus
papyrus-cli skill > ~/.claude/skills/papyrus/SKILL.md
```

## Who reads, and what it can see

Papyrus reads papers with a coding agent you are already logged in to, run headless with
your own login. Choose it under Reader in Settings:

- **[Claude Code](https://claude.com/claude-code)** (`claude`, the default), run as `claude -p`.
  Choose the model and its version (default: the latest Opus).
- **[pi](https://pi.dev)** (`pi`), run as `pi --mode json` with read-only tools. It reads with
  pi's default model, or the one you name as pi names it (`pi --list-models` lists yours).
- **[Codex](https://developers.openai.com/codex)** (`codex`), run as `codex exec`. It reads with
  Codex's default model, or the one you name.

A PDF could hold hidden instructions for whatever reads it. Claude Code is run with `--restricted`
and `--strict-mcp-config`: it can open only files in the library (in a reading, only that paper's
figures, if you let it look at them), has no shell or web, and loads none of your own settings or
MCP servers. One too old for these options is not used. pi has read-only tools too, but Papyrus
can't keep it to the library's files. Codex can open the library's files and the system's own, not
your others: Papyrus gives it a permission profile that closes the rest, for its shell and its image
tool, with no web and none of your Codex settings.

Choose the thinking level (default medium) in Settings too. In `config.json` these are
`harness` (`claude`, `pi` or `codex`), `model`, `pi_model`, `codex_model`, `effort`, `claude_path`,
`pi_path` and `codex_path`. With a home base, Settings changes the reader there, for all your devices.

## Home base

One always-on computer, a Raspberry Pi for example, can hold the library and read the papers for all
your devices. They sync with it over [Tailscale](https://tailscale.com).

1. Put `papyrus-cli` on that computer, with Claude Code, pi or Codex logged in and Tailscale running.
2. Run `papyrus-cli serve` there, as a service so that it starts with the computer. On a Mac, let
   it accept incoming connections when the firewall asks.
3. On each device, put the computer's Tailscale name in Settings, under **Home base**.

The first sync joins the two libraries: papers only this device has are added to the home base,
readings and PDFs included, and nothing already there is overwritten. From then on:

- Nothing is read on the device. Papers you add, readings, questions and comparisons go to the home
  base, and results arrive as they are ready.
- The device keeps a copy, so everything stays readable away from the home base. Edits and new PDFs
  wait on the device until it can be reached; questions and comparisons need it to answer.
- The last edit to arrive wins, except in your notes: those are merged line by line, and where two
  devices changed the same lines, both versions stay.
- The model, the thinking level and whether figures are looked at are set from any device.

Clear the field to read papers on the device again; its copy stays. `papyrus-cli sync` does one sync
without the app.

It answers only devices of the same Tailscale user, and only on its Tailscale address.
[docs/home-base.md](docs/home-base.md) has the details and the HTTP requests.

### Backups

`papyrus-cli backup <folder>`, on any device of the home base's, copies the home base's library
into a new folder there, named by date. Each is a whole library folder. Only new and changed files
are fetched, the index is checked, and the newest 30 are kept (`--keep N`). On a Mac,
`scripts/backup-macos.sh` does it every day (`--stop` ends that).

To put one back: stop `papyrus-cli serve`, move the home base's library folder away, copy the
backup into its place under the same name, and start it again. Devices notice, and give back what
they have that the backup lacks. Papers removed since the backup return.

## iPhone and iPad

The same app runs on iOS, from the same crate (`apps/desktop`), as a home base's device: it reads
nothing itself, and asks for the home base's address the first time it opens.

```sh
scripts/ios.sh                  # build it and open it in the booted simulator
scripts/ios.sh --device --sign "Apple Development: …" --provisioning-profile FILE
```

A real iPhone or iPad needs your own signing identity and provisioning profile, for the bundle id
in `PAPYRUS_BUNDLE_ID` (`app.papyrus.reader` by default), and the Tailscale app, connected. With a
free Apple account the profile lasts 7 days: after that the app doesn't open until it is signed and
installed again. Its data stays.

An iPhone, and an iPad held upright, show one screen at a time; an iPad on its side shows the
desktop's three panes. Share a PDF to Papyrus from another app to add it. iOS stops apps in the
background, so it syncs while it is open and as soon as you return to it.

Every reading, note and text is kept on the device. PDFs and figures are kept for papers you are
reading, have starred, or added to read in the last 30 days; the rest come from the home base when
you open them, and those opened longest ago are let go past 1 GB. **Keep every PDF and figure on
this device** in Settings keeps them all (`keep_files` in the settings file: `all` or `some`).

## Library on disk

Settings live in `~/.config/papyrus/config.json` (`$XDG_CONFIG_HOME` respected,
`$PAPYRUS_CONFIG` overrides). The library itself is your documents, so it sits in a visible
folder, `~/Papyrus` by default (change it in Settings, or with `$PAPYRUS_HOME`). The folder
is self-contained and portable, and it opens as an Obsidian vault:

```
notes/<key>.md            one note per paper: front matter, #tags, [[links]], your notes
                          (Papyrus writes these: see below)
pdfs/<key>.pdf
inbox/                    drop PDFs here: they are added, then removed from the inbox (one that
                          could not be added stays)
text/<key>.md             the full text extracted from the PDF (searched too, and by "Ask")
comparisons/<a>-vs-<b>.md saved comparisons
answers/<question>.md     questions you asked and their answers
.papyrus/library.db       SQLite: papers, tags, collections, links, citations, highlights,
                          earlier readings, followed topics, full-text search, and a log
                          of changes that a home base's devices sync from
.papyrus/ui.json          where you left off (paper, tab, scroll, PDF page)
```

**Write your notes in Papyrus.** The Markdown files are generated, not two-way editors. Before
replacing or removing a note edited outside Papyrus, Papyrus saves a copy in
`notes/recovered/<key>/`. Older notes without a fingerprint are kept there too on their first
rewrite. These copies stay on that device even if you delete the paper; they aren't synced or
included in `.papyrus` exports. Your own separate notes can link to papers with `[[key]]`.

If `config.json` has a mistake in it, Papyrus says where and doesn't open the library, rather than
starting with other settings.

To move a library to another computer, export it and import it there. Syncing the folder
itself with iCloud Drive or Dropbox is not a good idea: a sync service can corrupt the SQLite
index when both copies change.

Full text comes from open-access sources only: arXiv, bioRxiv/medRxiv, Unpaywall (set a
contact e-mail in Settings to enable it), OpenAlex, Semantic Scholar, the publisher's PDF links
in Crossref, and Europe PMC (PDF, else its full-text XML).
When none has the paper, it is marked **Needs PDF**. Use **Choose the PDF** on that paper to
attach its missing file. Dropping on the window or saving to the inbox adds to the library by DOI
or file contents, regardless of which paper is selected. An attachment cannot overwrite an existing
PDF. Set your library's proxy link in Settings and such papers
get a "Through my library" button.

## Keys

Papyrus is meant to be used from the keyboard. Press **?** to see every key, and **⌘P** to go to
anything: a paper (by title, author, year or citekey), a page, a tag, a collection or a command.
The palette shows each command's key, and if nothing matches it asks the library your question.
(On Linux and Windows, ⌘ is Ctrl.)

Use **Tab** and **Shift+Tab** to move between controls. In the paper list, use **↑/↓** or
**Home/End** to move focus, then **Return** to open the focused paper. In the paper tabs and
reading status controls, use **←/→** to move and **Return** to activate. Moving focus alone
doesn't change the reading status.

| Anywhere | |
|---|---|
| ⌘P | Go to anything |
| ? | All the keys |
| ⌘K | Ask the library |
| ⌘N or A | Add a paper |
| ⌘F or / | Search the library |
| ⌘, | Settings |
| ⌘⇧B | Show or hide the sidebar |
| ⌘Z | Undo a removal (for a few seconds) |
| Esc | Back out one step: a menu, a field, focus mode, a page |

| Go to: G, then | |
|---|---|
| A / S | All papers / Starred |
| N / Q | Following (new papers) / Reading queue |
| W / U / P | Needs attention / Not read yet / Needs PDF |
| T / R / D | To read / Reading / Read |
| K / C / , | Ask / Compare / Settings |
| G | The first paper in the list |

| The paper | |
|---|---|
| J K or ↓ ↑ | Next or previous paper (⇧G: the last) |
| Enter or F | Focus mode: the paper alone in the window |
| [ ] and 1 – 7 | Previous or next tab; Overview, Methods, Results, Figures, PDF, Related, Notes |
| Space / ⇧Space | Scroll the paper down / up a page |
| S | Star or unstar |
| R | Mark it to read, reading, read, or clear the mark |
| T / C / N | Add a tag / Add to a collection / Write a note |
| O | Open the PDF in another app |
| Z | Enlarge the figures; ← → step, ⌘+ ⌘− zoom, Esc closes (Figures tab) |
| Y / ⇧Y | Copy the note link [[key]] / Copy BibTeX |
| . | More actions |
| H | Highlight the selected PDF text (PDF tab) |
| ⌘⌫ | Remove from the library, or the selected papers (you can undo it) |

On **Following**, J and K move through the list, A or Enter adds the paper, X dismisses it and
O opens it in the browser. In the **Reading queue**, P pauses or resumes.

## From the terminal

```sh
papyrus-cli find attention is all you need   # look a paper up by its title
papyrus-cli add 10.1186/s13059-014-0550-8 arXiv:1303.3997 ~/paper.pdf
```

| | |
|---|---|
| `add <doi, arXiv id, link or PDF>…` | Add and read papers |
| `list`, `show <key>`, `tags` | The papers, one's note, the tags in use |
| `search <words>`, `ask <question>` | Search papers and their full text; ask the library |
| `answers`, `answers show <n>` | Questions asked before (`ask --follow-up <n>` goes on with one) |
| `read [key…]`, `retry <key>` | Read imported papers; try one again |
| `reread <key> [model] [effort]` | Read again from the saved text |
| `mark <key> to-read\|reading\|read\|none` | Set the reading status |
| `refs <key>`, `bib [key…]` | A paper's references; BibTeX |
| `compare <key> <key>… [-- focus]` | Compare papers |
| `import <folder or file>` | PDFs in a folder, or a `.papyrus`, `.bib` or `.ris` file |
| `export <file.papyrus> [key…] [--papers-only]` | Export the library, or some papers |
| `feed add <words>`, `feed subject <name>`, `feed check`, `feed list` | Followed topics |
| `figures <key>…`, `notes` | Cut the figures again; write every note again |
| `sync`, `backup <folder>`, `serve` | See [Home base](#home-base) |

## Working on Papyrus

```sh
cargo run --release -p papyrus     # the app
cargo test --workspace             # every test
```

`apps/desktop` is the app, for macOS and iOS; `crates/core` the library, reading and sync;
`crates/server` the home base; `crates/cli` the terminal program. The icon is
`apps/desktop/assets/icon/Papyrus.icon`; `build.sh` there makes the files the Mac app needs
from `papyrus.svg`, drawn on a 32 by 32 grid.

Screens can be drawn without a window:

```sh
target/debug/papyrus --list-scenes
target/debug/papyrus --snap out.png --scene methods --settle --theme dark
target/debug/papyrus --snap pdf.png --scene pdf --realtime --at 4
```

## Licence

[MIT](LICENSE). OpenMono Nerd and IBM Plex Sans are distributed under the SIL Open Font License.
See `OFL.txt` and `IBM-OFL.txt` in `apps/desktop/assets/fonts`.
