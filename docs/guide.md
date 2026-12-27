# The guide

Every feature, the keys, the terminal commands and the files. For what Papyrus is and how to install
it, see the [README](../README.md).

- [Features](#features)
- [Keys](#keys)
- [Terminal commands](#terminal-commands)
- [Settings and the library on disk](#settings-and-the-library-on-disk)

## Features

- **Reading status.** Mark papers to read, reading or read, and filter by status in the sidebar or with the list's filter button.
- **Read it again.** Re-read a paper with another model or thinking level. Papyrus reuses the
  saved text, and earlier readings are kept so you can restore one.
- **Dark pages.** While the app is dark, PDF pages can be too (`d`, or the moon over the PDF): light text
  on dark paper, with photos as they are. The PDF isn't changed.
- **Find in the PDF.** On the PDF tab, press ⌘F (on a phone, ⋯ and *Find in the PDF…*) to find words
  in the paper, also where a line break splits them. ⌘G and ⌘⇧G step through the places.
- **Contents and tables.** On the PDF tab, press I (on a phone, ⋯ and *Contents and tables*) for a
  list of the PDF's sections and tables. Click one to go to it. The button beside a table copies it as
  CSV. When a PDF has no bookmarks the sections are found from its headings, and tables are rebuilt from
  where their words stand, so check a copied table against the page. Only tables with a caption are listed.
- **See where a link leads.** In a PDF whose citations are links, rest the pointer on one to read the
  reference without leaving the page. A link to a figure shows the figure; any other shows the place it
  goes to. PDFs without such links have none to show.
- **Back in the PDF.** After following a link or a page reference in a PDF, press ⌘[ or the arrow over it
  to return to where you were, and ⌘] to go forward again. Links to the web open in your browser.
- **Ask.** Press ⌘K to ask a question across your library; the answer cites the papers. You can ask
  follow-ups. Each conversation is saved to `answers/`, and the Ask page lists them, to open, go on
  with or delete. Like comparisons, they stay on the device that asked. The papers closest to the
  question are put first, whatever their age, and the reader can search the others.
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
- **Fonts.** In **Settings → Fonts → Prose**, choose IBM Plex Sans (the default) or Open Mono for
  readings, answers and notes. Titles, controls, tables and code use Open Mono. The choice is local to
  this device and doesn't change PDFs or Markdown files.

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
| I | The PDF's sections and tables (PDF tab) |
| ⌘⌫ | Remove from the library, or the selected papers (you can undo it) |

On **Following**, J and K move through the list, A or Enter adds the paper, X dismisses it and
O opens it in the browser. In the **Reading queue**, P pauses or resumes.

## Terminal commands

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
| `sync`, `backup <folder>`, `serve` | See [Home base](../README.md#home-base) |

`papyrus-cli --help` lists them all. Every command takes `--json`, and the exit status tells a mistake
from a paper that isn't there or a home base that can't be reached. Deletions need `--yes`.

## Settings and the library on disk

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

What reads papers is set in Settings, or in `config.json` as `harness` (`claude`, `pi` or `codex`),
`model`, `pi_model`, `codex_model`, `effort`, `claude_path`, `pi_path` and `codex_path`.
