<p align="center">
  <img src="apps/desktop/assets/icon/papyrus.svg" width="96" alt="">
</p>

# Papyrus

**An AI reads your scientific papers with you, and files what it finds in a library you own.**

Give Papyrus a title, a DOI, a link or a PDF. Claude Code, pi or Codex, running on your own login,
reads the paper and writes a structured digest: a short summary, the key findings with their
evidence and page, methods, statistics, limitations, equations and a glossary. It tags the paper and
links it to the related ones you have. Then you can search, question and compare all of them.

It runs on Mac and Linux, the iPhone and iPad, and in a terminal. An always-on computer, such as a Raspberry
Pi, can hold the library and do the reading for all your devices.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/tour-dark.gif">
  <img src="docs/images/tour.gif" alt="A tour: a paper's overview, results, figures and PDF, then an answer drawn from the library">
</picture>

**Download 0.1.2:** [Mac](https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-0.1.2-macos-universal.dmg) ·
[Ubuntu, Debian](https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-0.1.2-linux-x64.deb) ·
[other Linux](https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-0.1.2-linux-x64.AppImage) ·
[all files](https://github.com/guillechuma/papyrus/releases/tag/v0.1.2)

[What it does](#what-it-does) · [Where it runs](#where-it-runs) · [Install](#install) ·
[Home base](#home-base) · [iPhone and iPad](#iphone-and-ipad) · [Who reads](#who-reads-and-what-it-can-see) ·
[How it is built](#how-it-is-built) · [Guide](docs/guide.md)

## What it does

**Collect**
- Add papers by title, DOI, arXiv id, link or PDF. Papyrus finds the open-access copy when there is one.
- Follow topics and bioRxiv subjects, and add new papers with one key.
- Import from Zotero, Mendeley or EndNote (BibTeX, RIS), or drop PDFs in an inbox folder.
- A paper you already have is recognized, even as another copy of its PDF.

**Read**
- Every finding and number says which PDF page it is on. Click it to check it at the source.
- Figures are cut out with their captions, to browse and zoom.
- Read the PDF itself, with its contents beside it, dark pages, find, and highlights with comments.
- Rest the pointer on a citation in the PDF to read the reference, or on "Fig. 2" to see the figure.
- Copy a table from a PDF as CSV.
- Read a paper again with another model or thinking level; earlier readings are kept.

**Connect**
- Ask a question across the library, and follow up. Answers cite your papers.
- Compare papers side by side in a table.
- Search titles, findings, notes, highlights and the papers' full text.
- See which of your papers cite each other, and add the references you lack.

**Keep**
- Notes are Markdown, PDFs are files, and the folder opens as an Obsidian vault.
- Tags, collections, stars, reading status, and BibTeX to copy.
- Export everything, or a few papers, as one file that another Papyrus can import.

| | |
|---|---|
| ![An answer that cites papers in the library](docs/images/ask.png) | ![A paper's figures with their captions](docs/images/figures.png) |
| **Ask** answers from your papers, and cites them | **Figures**, cut from the PDF with their captions |
| ![The overview of a paper](docs/images/papyrus.png) | ![A paper's results on a dark background](docs/images/results-dark.png) |
| **Overview**: the paper in one paragraph, then its findings | **Dark**, following the system |

Nearly everything has a key: press **?** to see them, and **⌘P** to go to anything. The
[guide](docs/guide.md) describes every feature.

## Where it runs

| | What you get | Reads papers itself |
|---|---|---|
| **Mac** | The full app, and `papyrus-cli` | Yes, or through a home base |
| **Linux PC** | The same app and `papyrus-cli`. New, and tried only on Ubuntu | Yes, or through a home base |
| **iPhone, iPad** | The same app, laid out for touch | No, it needs a home base |
| **Raspberry Pi, Linux server** | `papyrus-cli`, also as the home base | Yes |
| **Terminal, scripts, agents** | `papyrus-cli`, with JSON output and a skill for coding agents | Yes, or through a home base |

Two ways to use it:

- **One computer.** The library is a folder on it, and it reads the papers. Nothing else to set up.
- **Several devices.** One always-on computer is the [home base](#home-base). Every device keeps a
  copy to read offline, and changes sync over your own Tailscale network.

The app is written to run on Windows too, but hasn't been tested there.

![Papyrus on a phone: the list, a paper, an answer](docs/images/phone.png)

## Install

Papyrus reads with a program you already have. Install one of these and log in first:
[Claude Code](https://claude.com/claude-code), [pi](https://pi.dev) or
[Codex](https://developers.openai.com/codex). Papyrus uses that login, so there is no API key to set,
and readings count toward that plan.

Then download the app. This is an early version:

| | Download |
|---|---|
| **Mac**, macOS 13 or later | [papyrus-0.1.2-macos-universal.dmg](https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-0.1.2-macos-universal.dmg) |
| **Ubuntu 22.04, Debian 12** or later | [.deb for PCs](https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-0.1.2-linux-x64.deb), [.deb for ARM](https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-0.1.2-linux-arm64.deb) |
| **Other Linux**, as recent | [AppImage for PCs](https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-0.1.2-linux-x64.AppImage), [AppImage for ARM](https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-0.1.2-linux-arm64.AppImage) |

**On a Mac**, open the file and drag Papyrus onto Applications. The app isn't signed with a paid Apple
developer account, so macOS stops it the first time. Open it once, then go to **System Settings →
Privacy & Security**, choose **Open Anyway** next to Papyrus, and open it again. If you would rather
not, [build it yourself](#build-it-yourself).

**On Ubuntu or Debian**, run `sudo apt install ./papyrus-0.1.2-linux-x64.deb` in the folder you
downloaded it to.

**On other Linux systems**, make the AppImage executable and run it. Some systems need FUSE installed
for that:

```sh
chmod +x papyrus-0.1.2-linux-x64.AppImage
./papyrus-0.1.2-linux-x64.AppImage
```

On Linux the app needs a graphics driver with Vulkan, which current desktops have.

### First steps

1. Open Papyrus. If you don't use Claude Code, choose your reader in **Settings → Reading**.
2. Type a paper's title, paste a DOI, or drop a PDF on the window. To try it, add
   `10.1186/s13059-014-0550-8`. A reading takes a minute or more.
3. In Settings, add a contact e-mail. It lets Papyrus ask Unpaywall for free copies of papers.

To update, install the newer version over the old one. Removing the app leaves your library in
`~/Papyrus`.

### The terminal program

`papyrus-cli` comes on its own, for [Mac](https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-cli-0.1.2-macos-universal.tar.gz),
[Linux PCs](https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-cli-0.1.2-linux-x64.tar.gz) and
[ARM Linux](https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-cli-0.1.2-linux-arm64.tar.gz). For example, on a Mac:

```sh
mkdir -p ~/.local/bin
curl -L https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-cli-0.1.2-macos-universal.tar.gz | tar -xz -C ~/.local/bin papyrus-cli
```

With `~/.local/bin` in your `PATH`:

```sh
papyrus-cli add 10.48550/arXiv.1706.03762 --wait    # until it has been read
papyrus-cli ask "What do these papers disagree on?"
```

**For a coding agent.** This teaches Claude Code, or another agent that takes skills, to use your library:

```sh
mkdir -p ~/.claude/skills/papyrus
papyrus-cli skill > ~/.claude/skills/papyrus/SKILL.md
```

### Build it yourself

You need [Rust](https://rustup.rs), which fetches the right version by itself. The first build compiles
everything and takes a while.

```sh
git clone https://github.com/guillechuma/papyrus.git
cd papyrus
```

**On a Mac**, with the Xcode command line tools (`xcode-select --install`), this puts Papyrus in
`~/Applications` and installs `papyrus-cli`. To update, run `git pull` and the script again:

```sh
scripts/install-macos.sh
```

**On Ubuntu** 22.04 or later:

```sh
sudo apt install build-essential curl git libxkbcommon-dev libwayland-dev
scripts/package.sh --rune               # Rune's packager, once
scripts/package.sh                      # makes a .deb, an AppImage and papyrus-cli in dist/
sudo apt install ./dist/papyrus-*.deb
```

**Only the terminal program**: `cargo install --locked --path crates/cli`

## Home base

One always-on computer, a Raspberry Pi for example, can hold the library and read the papers for all
your devices. They sync with it over [Tailscale](https://tailscale.com).

1. Put `papyrus-cli` on that computer, with Claude Code, pi or Codex logged in and Tailscale running.
2. Run `papyrus-cli serve` there, as a service so that it starts with the computer
   ([below](#on-a-raspberry-pi-or-linux) for Linux). On a Mac, let it accept incoming connections when
   the firewall asks.
3. On each device, put the computer's Tailscale name in Settings, under **Home base**.

The first sync joins the two libraries: papers only this device has are added to the home base,
readings and PDFs included, and nothing already there is overwritten. From then on:

- Nothing is read on the device. Papers you add, readings, questions and comparisons go to the home
  base, and results arrive as they are ready.
- The device keeps a copy, so everything stays readable away from the home base. Edits and new PDFs
  wait on the device until it can be reached; questions and comparisons need it to answer.
- The last edit to arrive wins, except in your notes: those are merged line by line, and where two
  devices changed the same lines, both versions stay.
- What reads (Claude Code, pi or Codex), its thinking level and whether it looks at figures are set
  from any device, and so is Claude's model.

Clear the field to read papers on the device again; its copy stays. `papyrus-cli sync` does one sync
without the app.

It answers only devices of the same Tailscale user, and only on its Tailscale address.
[docs/home-base.md](docs/home-base.md) has the details and the HTTP requests.

### On a Raspberry Pi or Linux

A Raspberry Pi 3 with 1 GB of memory is enough. It needs a 64-bit system as recent as Debian 12. On the
Pi (for a PC, take `linux-x64` instead of `linux-arm64`):

```sh
mkdir -p ~/.local/bin
curl -L https://github.com/guillechuma/papyrus/releases/download/v0.1.2/papyrus-cli-0.1.2-linux-arm64.tar.gz | tar -xz -C ~/.local/bin papyrus-cli
```

Then save this as `~/.config/systemd/user/papyrus.service`:

```ini
[Unit]
Description=Papyrus home base

[Service]
Environment=PATH=%h/.local/bin:/usr/local/bin:/usr/bin:/bin
ExecStart=%h/.local/bin/papyrus-cli serve
Restart=on-failure

[Install]
WantedBy=default.target
```

Then start it, and keep it running while you are logged out:

```sh
systemctl --user enable --now papyrus
loginctl enable-linger
```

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

Your library stays on your devices, but reading isn't necessarily local: the reader you choose sends
the paper's text, your tags, the library's catalog and, if you allow it, the figures to its provider.
Ask and Compare can also read your notes and full texts. Check the provider's data policy before using
confidential material. A digest can be wrong; the page references are there so you can check it.

## How it is built

```mermaid
flowchart LR
  subgraph Devices
    mac["Mac app"]
    ios["iPhone, iPad app"]
    cli["papyrus-cli"]
  end
  subgraph Base["Home base (optional)"]
    server["papyrus-cli serve"]
    lib[("Library: notes, PDFs, SQLite")]
    reader["Claude Code, pi or Codex"]
  end
  mac & ios & cli <-->|"sync over Tailscale"| server
  server --> lib
  server --> reader
```

Without a home base, the desktop app and `papyrus-cli` hold the library and run the reader themselves.

| | |
|---|---|
| `apps/desktop` | The app: one crate for macOS, Linux and iOS |
| `crates/core` | The library: papers, reading, search, figures, import and export, sync |
| `crates/server` | The home base |
| `crates/cli` | `papyrus-cli` |
| `scripts` | Installing on a Mac, making the packages, building for iOS, daily backups |
| `skills/papyrus` | The guide for coding agents |
| `docs` | The [guide](docs/guide.md), and [how the home base works](docs/home-base.md) |

It is all Rust. The interface is built with [Rune](https://github.com/anomalyco/rune), and PDFs are
read and shown with [Darkline](https://github.com/anomalyco/darkline).

```sh
cargo run --release -p papyrus     # the app
cargo test --workspace             # every test
```

Screens can be drawn without a window, which is how the pictures here were made:

```sh
target/release/papyrus --list-scenes
target/release/papyrus --snap out.png --scene methods --settle --theme dark
target/release/papyrus --snap pdf.png --scene pdf --realtime --at 4
```

The icon is `apps/desktop/assets/icon/Papyrus.icon`; `build.sh` there makes the files the Mac app needs
from `papyrus.svg`, drawn on a 32 by 32 grid.

## Licence

[MIT](LICENSE). OpenMono Nerd and IBM Plex Sans are distributed under the SIL Open Font License.
See `OFL.txt` and `IBM-OFL.txt` in `apps/desktop/assets/fonts`.

The paper open in the pictures is [Love, Huber and Anders, 2014](https://doi.org/10.1186/s13059-014-0550-8),
published under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
