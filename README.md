# Papyrus

A scientific paper reader, summarizer and knowledge base. Give it a DOI, an arXiv id, a link
or a PDF. Claude reads the paper and files a structured digest: TL;DR, key findings with
evidence, methods, datasets, statistics, results, limitations, significance and a glossary.
It also pulls out the key equations (rendered as math, in the app and in Obsidian), tags the
paper from your existing vocabulary, and links it to related papers already in your library.
Copy a BibTeX entry from any paper, or run `papyrus-cli bib` for the whole library.

Around the reading:

- **Reading status.** Mark papers to read, reading or read, and filter by status in the sidebar or with the list's filter button.
- **Read it again.** Re-read a paper with another model or thinking level. Papyrus reuses the
  saved text, and earlier readings are kept so you can restore one.
- **Citations.** Each paper's reference list comes from Crossref. References already in your
  library are linked both ways ("cites" and "cited by", also in the notes), and the others can
  be added with one click.
- **Highlights.** Select text in the PDF and press H to save a highlight with a comment. Highlights
  go into the paper's note and are included in search.
- **Compare.** Pick papers in the list with the columns button, optionally give a focus, and get
  a side-by-side comparison table, saved to `comparisons/`.
- **New papers.** Follow topics to get recent papers from arXiv, bioRxiv/medRxiv (via Europe PMC)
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
- **Undo.** Removing a paper, a tag, a collection, a highlight, a topic or a new paper can be
  undone for a few seconds (⌘Z or the Undo button in the status bar).
- **Inbox.** Save PDFs into `inbox/` inside the library (point your browser's downloads for
  papers there). They are added, read and moved out of the inbox, so nothing is stored twice.
  A PDF already in the library is recognized and skipped; one that fails stays in the inbox.
- **Watch folder (optional).** Also take in PDFs from a folder of your own, such as Downloads.
  Papyrus only copies from it and never deletes anything there.
- **Export and import.** Export the whole library, the papers in the list, or one paper as a
  single `.papyrus` file: papers, Claude's readings (and earlier ones), tags, collections,
  links, PDFs and extracted text, plus, unless you untick it in Settings, your notes,
  highlights, stars and reading status. Importing one (Settings, or drop it on the window)
  merges it: papers already in the library gain what the file adds and nothing is
  overwritten; new papers arrive already read, so no Claude time is spent on them again.
- **Coming from Zotero, Mendeley or EndNote.** Import a BibTeX (`.bib`) or RIS (`.ris`) export.
  PDFs come from the file paths in it when they are on this computer, otherwise they are
  fetched by DOI or arXiv id. Keywords become tags. Papers already in the library only gain
  tags. Imported papers are marked **Not read yet**: Claude reads one when you press
  *Read with Claude* on it, or all of them with *Read all* in the sidebar's "Needs attention"
  view. An import never spends Claude time on its own.
- **Claude's queue.** Claude reads one paper at a time. Its page (click
  the status bar, or press G then Q) shows the paper being read, how long it has taken and with
  which model, and the papers waiting. Pause the queue, stop a reading, read a paper next, or
  take papers out (they go back to Not read yet). Papers that couldn't be read are listed with
  Try again, and the readings finished this session with their times.
- **Page references.** Claude cites the PDF page for each finding, number and claim, as
  (p. 5). Click one to open the PDF at that page; in the Obsidian note it links into the PDF.
  Pages are checked against the PDF, so a page it doesn't have is dropped. Readings made
  before this have none until you read the paper again.
- **Focus mode.** Press F or Enter (or the expand button) to show the open paper alone, filling the
  window, with nothing around it; Esc brings back the sidebar and list.

The look is a lab notebook: blue-black ink on cool paper (pale ink on a dark desk at night).
Highlighter yellow marks only what matters: each paper's one-sentence summary and your own
highlights.

Built with [Rune](https://github.com/anomalyco/rune). PDFs are read and shown with
[Darkline](https://github.com/anomalyco/darkline). Set in OpenMono Nerd.

## Run

```sh
cargo run --release -p papyrus            # the app
cargo run --release -p papyrus-cli -- add 10.1186/s13059-014-0550-8 arXiv:1303.3997 ~/paper.pdf
```

On macOS, `scripts/install-macos.sh` builds both and installs `~/Applications/Papyrus.app`
with its icon. The icon is drawn in `apps/desktop/assets/icon/papyrus.svg`; its `build.sh`
renders `Papyrus.icns` from it.

The CLI (`papyrus-cli help`) also has `list`, `show <key>`, `ask`, `bib`, `reread <key> [model] [effort]`,
`mark <key> to-read|reading|read`, `refs <key>`, `compare <k1> <k2>… [-- focus]`,
`import <folder>`, `import <file.papyrus|file.bib|file.ris>`, `read [key…]`,
`export <file.papyrus> [keys…] [--papers-only]`, `feed add <words>|check|list` and `serve`.

Papyrus reads papers with a coding agent you are already logged in to, run headless with
your own login. Choose it under Reader in Settings:

- **[Claude Code](https://claude.com/claude-code)** (`claude`, the default), run as `claude -p`.
  Choose the model and its version (default: the latest Opus).
- **[pi](https://pi.dev)** (`pi`), run as `pi --mode json` with read-only tools. It reads with
  pi's default model, or the one you name as pi names it (`pi --list-models` lists yours).

A PDF could hold hidden instructions for whatever reads it. Claude Code is run with `--restricted`
and `--strict-mcp-config`: it can open only files in the library (in a reading, only that paper's
figures, if you let it look at them), has no shell or web, and loads none of your own settings or
MCP servers. One too old for these options is not used. pi has read-only tools too, but Papyrus
can't keep it to the library's files.

Choose the thinking level (default medium) in Settings too. In `config.json` these are
`harness` (`claude` or `pi`), `model`, `pi_model`, `effort`, `claude_path` and `pi_path`.

## Home base (in progress)

`papyrus-cli serve` makes a library a home base: one always-on machine holds the library and
reads papers, and the other devices sync with it over [Tailscale](https://tailscale.com). It
listens only on the machine's Tailscale address (found with `tailscale ip -4` when it starts;
`--port` sets the port, 7420 by default) and answers only devices that belong to the same
Tailscale user as the machine. Requests from web pages are refused, and so is any name for the
machine other than its Tailscale name or address. `--address 127.0.0.1` runs it for this machine alone, to try it.
Nothing about your tailnet is stored in Papyrus.

```
GET  /v1/status?since=N&run=ID   version, reader, queue, latest change, whether a backup was put back
GET  /v1/changes?since=N          records changed after N, as they are now (sync pull)
POST /v1/ops                      {"ops": [...], "ids": [...]}: a device's edits and requests (sync push)
GET  /v1/files/<path>             a paper's PDF, text or figure (ETag: its content hash)
PUT  /v1/pdfs/<key>               the PDF for a paper; POST /v1/pdfs?name=… adds a new one
PUT  /v1/reading                  {"model", "effort", "show_figures"}: how it reads from now on
GET  /v1/queue                    what is being read and what waits
GET  /v1/papers                   which papers it has (key, DOI, PDF hash)
GET  /v1/backup                   every file, for a backup; …/library.db and …/file?path= give them
POST /v1/import                   a .papyrus file: papers from a library that joins
POST /v1/ask, /v1/compare         start a question or comparison; GET /v1/jobs/<id> for it
```

On macOS the firewall asks whether `papyrus-cli` may accept incoming connections the first
time it serves; allow it, or other devices can't reach it.

A device syncs with the home base set in Settings, under **Home base** (its Tailscale name,
`name:port`, or a URL; `home_base` in the settings file). From then on nothing is read on the
device: papers and PDFs you add, readings, questions and comparisons go to the home base. Its
queue shows under **Reading queue**, and results arrive as they are ready. The device keeps a
full copy, so everything stays readable away from the home base. Edits (tags, notes, highlights,
shelves) show at once; they and any PDFs you add wait on the device until the home base can be
reached. Questions and comparisons need it to answer. The last edit to reach the home base wins,
except in your notes: edits made on two devices are merged line by line, and where both changed the
same lines, both versions stay.

The first sync joins the two libraries: papers only this device has are added to the home base,
readings and PDFs included, and nothing already there is overwritten. Clear the field to read
papers on the device again; its copy stays.

The home base's model, thinking level and whether it looks at figures are set from any device, under
**Reading** in Settings, and apply from the next paper on.

`papyrus-cli sync` does one sync without the app, for a daily job. With a home base set, the
other commands go through it too: `add`, `import`, `read`, `retry`, `reread`, `mark`, `feed`,
`ask` and `compare`.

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
in `PAPYRUS_BUNDLE_ID` (`app.papyrus.reader` by default), and the Tailscale app, connected.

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
pdfs/<key>.pdf
inbox/                    drop PDFs here: they are added, then removed from the inbox (one that
                          could not be added stays)
text/<key>.md             the full text extracted from the PDF (what "Ask" searches)
comparisons/<a>-vs-<b>.md saved comparisons
.papyrus/library.db       SQLite: papers, tags, collections, links, citations, highlights,
                          earlier readings, followed topics, full-text search, and a log
                          of changes that a home base's devices sync from
.papyrus/ui.json          where you left off (paper, tab, scroll, PDF page)
```

To move a library to another computer, export it and import it there. Syncing the folder
itself with iCloud Drive or Dropbox is not a good idea: a sync service can corrupt the SQLite
index when both copies change.

Full text comes from open-access sources only: arXiv, bioRxiv/medRxiv, Unpaywall (set a
contact e-mail in Settings to enable it), OpenAlex, Semantic Scholar, the publisher's PDF links
in Crossref, and Europe PMC (PDF, else its full-text XML).
When none has the paper, it is marked **Needs PDF**. Drop the PDF on the window, or save it to
the inbox: it finds its paper by DOI. Set your library's proxy link in Settings and such papers
get a "Through my library" button.

## Keys

Papyrus is meant to be used from the keyboard. Press **?** to see every key, and **⌘P** to go to
anything: a paper (by title, author, year or citekey), a page, a tag, a collection or a command.
The palette shows each command's key, and if nothing matches it asks the library your question.
(On Linux and Windows, ⌘ is Ctrl.)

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
| N / Q | New papers / Claude's queue |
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
| ⌘⌫ | Remove from the library (you can undo it) |

On **New papers**, J and K move through the list, A or Enter adds the paper, X dismisses it and
O opens it in the browser. In **Claude's queue**, P pauses or resumes.

## Headless checks

```sh
cargo test -p papyrus-core
target/debug/papyrus --list-scenes
target/debug/papyrus --snap out.png --scene methods --settle --theme dark
target/debug/papyrus --snap pdf.png --scene pdf --realtime --at 4
```
