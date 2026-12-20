# Papyrus

A scientific paper reader, summarizer and knowledge base. Give it a DOI, an arXiv id, a link
or a PDF. Claude reads the paper and files a structured digest: TL;DR, key findings with
evidence, methods, datasets, statistics, results, limitations, significance and a glossary.
It also pulls out the key equations (rendered as math, in the app and in Obsidian), tags the
paper from your existing vocabulary, and links it to related papers already in your library.
Copy a BibTeX entry from any paper, or run `papyrus-cli bib` for the whole library.

Built with [Rune](https://github.com/anomalyco/rune). PDFs are read and shown with
[Darkline](https://github.com/anomalyco/darkline). Set in OpenMono Nerd.

## Run

```sh
cargo run --release -p papyrus            # the app
cargo run --release -p papyrus-cli -- add 10.1186/s13059-014-0550-8 arXiv:1303.3997 ~/paper.pdf
```

Requires [Claude Code](https://claude.com/claude-code) (`claude`) logged in. Papyrus runs it
headless (`claude -p`) with your own login. Choose the model (default Opus) and thinking
level (default medium) in Settings.

## Library on disk

Settings live in `~/.config/papyrus/config.json` (`$XDG_CONFIG_HOME` respected,
`$PAPYRUS_CONFIG` overrides). The library itself is your documents, so it sits in a visible
folder, `~/Papyrus` by default (change it in Settings, or with `$PAPYRUS_HOME`). The folder
is self-contained and portable, and it opens as an Obsidian vault:

```
notes/<key>.md            one note per paper: front matter, #tags, [[links]], your notes
pdfs/<key>.pdf
text/<key>.md             the full text extracted from the PDF (what "Ask" searches)
.papyrus/library.db       SQLite: papers, tags, collections, links, full-text search
```

Full text comes from open-access sources only: arXiv, bioRxiv/medRxiv, Europe PMC
(PDF, else its full-text XML) and Unpaywall (set a contact e-mail in Settings to enable it).
When none has the paper, it is marked **Needs PDF**. Drop the PDF on the window to finish it.

## Keys

| Key | Action |
|---|---|
| Ctrl+N / Ctrl+L | Add a paper |
| Ctrl+F | Search |
| Ctrl+K | Ask the library |
| Ctrl+, | Settings |
| ↑ / ↓ or j / k | Previous / next paper |
| 1 – 6 | Overview, Methods, Results, PDF, Connections, Notes |
| Ctrl+Shift+B | Toggle the sidebar |

## Headless checks

```sh
cargo test -p papyrus-core
target/debug/papyrus --list-scenes
target/debug/papyrus --snap out.png --scene methods --settle --theme dark
target/debug/papyrus --snap pdf.png --scene pdf --realtime --at 4
```
