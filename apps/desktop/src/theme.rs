//! Papyrus's look: a lab notebook. Blue-black ink on cool notebook paper (by night, pale ink
//! on a dark blue desk), with highlighter yellow kept for one job: marking what matters, the
//! digest's one-sentence summary and your own highlights. Open Mono for the interface,
//! with a separate face for reading.

use crate::state::App;
use papyrus_core::{ProseFont, Status};
use rune::{Color, El, TextStyle, hex, row, text};
use rune_kit::{Kit, PaletteSeed};

pub static FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/OpenMonoNerd-Regular.ttf"),
    include_bytes!("../assets/fonts/OpenMonoNerd-Bold.ttf"),
    include_bytes!("../assets/fonts/OpenMonoNerd-Italic.ttf"),
    include_bytes!("../assets/fonts/OpenMonoNerd-BoldItalic.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Italic.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Bold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-BoldItalic.ttf"),
];
pub const FAMILY: &str = "OpenMono Nerd";

pub const SECTION_GAP: f32 = 24.0;

pub fn kit(dark: bool, touch: bool) -> Kit {
    let (bg, fg): (u32, u32) = if dark { (0x161b22, 0xdfe4ec) } else { (0xeef0e6, 0x1e232b) };
    let seed = if dark {
        // Night desk: deep blue-grey, pale ink, a light fountain-pen blue.
        PaletteSeed { bg: Color::srgb(bg), fg: Color::srgb(fg), accent: hex("#93a9ff").unwrap() }
    } else {
        // Notebook paper with a faint green-grey cast, blue-black ink, fountain-pen blue.
        PaletteSeed { bg: Color::srgb(bg), fg: Color::srgb(fg), accent: hex("#2c50bd").unwrap() }
    };
    let mut k = Kit::from_palette(seed).with_touch_controls(touch);
    if touch {
        k.metrics.segmented = Some(rune_kit::SegmentedMetrics {
            height: 44.0,
            ..rune_kit::SegmentedMetrics::kit(&k)
        });
    }
    // Surfaces are paper with a little ink in it, never tinted by the accent: cards and
    // panels read as sheets on the desk.
    let steps = if dark { [0.045, 0.085, 0.125, 0.165] } else { [0.018, 0.033, 0.048, 0.063] };
    let layer = |t: f32| tint(bg, fg, t);
    k.c.layer_01 = layer(steps[0]);
    k.c.layer_02 = layer(steps[1]);
    k.c.layer_03 = layer(steps[2]);
    k.c.layer_04 = layer(steps[3]);
    // Rune's faint token targets 3:1. We also use it for small, meaningful text.
    k.c.text_faint = Color::srgb(if dark { 0xa2adbb } else { 0x525d68 });
    k.c.text_muted = Color::srgb(if dark { 0xbac4d0 } else { 0x404c59 });
    k.c.icon_faint = k.c.text_faint;
    k.c.border_focus = seed.accent;
    // The text editor inside the field, not just its surrounding frame, takes clicks.
    k.ty.ui_compact.line_height = k.ty.ui_compact.line_height.max(24.0);
    let mut buttons = rune_kit::ButtonMetrics::kit(&k);
    buttons.small.height = 24.0;
    k.metrics.button = Some(buttons);
    k.c.surface_raised = if dark { layer(steps[0]) } else { seed.bg.mix(hex("#ffffff").unwrap(), 0.55) };
    k.c.surface_raised_hover = layer(steps[2]);
    // A dialog dims the desk behind it enough to read as on top of it.
    k.c.scrim = Color::BLACK.alpha(if dark { 0.5 } else { 0.22 });
    k
}

/// `t` of the way from one sRGB colour to another as the eye sees it. `Color::mix` works in
/// linear light, where a little pale ink turns a dark desk grey.
fn tint(from: u32, to: u32, t: f32) -> Color {
    let part = |shift: u32| {
        let (a, b) = ((from >> shift & 0xff) as f32, (to >> shift & 0xff) as f32);
        (a + (b - a) * t).round() as u8
    };
    Color::srgb_u8(part(16), part(8), part(0))
}

/// Opaque so the contrast of text in selected rows is independent of the panel below.
pub fn selected(k: &Kit) -> Color {
    Color::srgb(if k.dark { 0x2a3038 } else { 0xdfe2d9 })
}

/// Highlighter: the fill behind marked text, and the ink to set on it.
pub fn marker(k: &Kit) -> (Color, Color) {
    if k.c.page.luminance() < 0.3 {
        (hex("#e9d64f").unwrap().alpha(0.2), hex("#f4eec8").unwrap())
    } else {
        (hex("#f8e55e").unwrap().alpha(0.5), hex("#1d2531").unwrap())
    }
}

/// How a reference list cites it: "Love et al., Genome Biology 2014".
pub fn citation(p: &papyrus_core::Paper) -> String {
    let who = p.author_line();
    let mut tail = String::new();
    if let Some(v) = &p.venue {
        tail.push_str(v);
    }
    if let Some(y) = p.year {
        if !tail.is_empty() {
            tail.push(' ');
        }
        tail.push_str(&y.to_string());
    }
    match (who.is_empty(), tail.is_empty()) {
        (true, _) => tail,
        (false, true) => who,
        (false, false) => format!("{who}, {tail}"),
    }
}

/// Nerd Font glyphs (Font Awesome range, present in every Nerd Font).
pub mod g {
    pub const HOME: &str = "\u{f015}";
    pub const BOOK: &str = "\u{f02d}";
    pub const STAR: &str = "\u{f005}";
    pub const STAR_O: &str = "\u{f006}";
    pub const TAG: &str = "\u{f02b}";
    pub const FOLDER: &str = "\u{f07b}";
    pub const FOLDER_OPEN: &str = "\u{f07c}";
    pub const REFRESH: &str = "\u{f021}";
    pub const WARN: &str = "\u{f071}";
    pub const COMMENTS: &str = "\u{f086}";
    pub const COG: &str = "\u{f013}";
    pub const SEARCH: &str = "\u{f002}";
    pub const PLUS: &str = "\u{f067}";
    pub const PDF: &str = "\u{f1c1}";
    pub const GITHUB: &str = "\u{f09b}";
    pub const CODE: &str = "\u{f121}";
    pub const BARS: &str = "\u{f0c9}";
    pub const LINK: &str = "\u{f0c1}";
    pub const TRASH: &str = "\u{f1f8}";
    pub const EXTERNAL: &str = "\u{f08e}";
    pub const CLOCK: &str = "\u{f017}";
    pub const CHECK: &str = "\u{f00c}";
    pub const TIMES: &str = "\u{f00d}";
    pub const BULB: &str = "\u{f0eb}";
    pub const DOWNLOAD: &str = "\u{f0ed}";
    pub const UPLOAD: &str = "\u{f0ee}";
    pub const SHARE: &str = "\u{f064}";
    pub const PENCIL: &str = "\u{f040}";
    pub const COPY: &str = "\u{f0c5}";
    pub const FILE_TEXT: &str = "\u{f0f6}";
    pub const BOOKMARK: &str = "\u{f02e}";
    pub const EYE: &str = "\u{f06e}";
    pub const CHECK_CIRCLE: &str = "\u{f058}";
    pub const RSS: &str = "\u{f09e}";
    pub const COLUMNS: &str = "\u{f0db}";
    pub const MOON: &str = "\u{f186}";
    pub const BRUSH: &str = "\u{f1fc}";
    pub const HISTORY: &str = "\u{f1da}";
    pub const SQUARE_O: &str = "\u{f096}";
    pub const CHECK_SQUARE: &str = "\u{f14a}";
    pub const SCROLL: &str = "\u{f15c}";
    pub const SPIN: &str = "\u{f110}";
    pub const FILTER: &str = "\u{f0b0}";
    pub const SORT: &str = "\u{f0dc}";
    pub const PAUSE: &str = "\u{f04c}";
    pub const PLAY: &str = "\u{f04b}";
    pub const STOP: &str = "\u{f04d}";
    pub const LEFT: &str = "\u{f053}";
    pub const RIGHT: &str = "\u{f054}";
    pub const UP: &str = "\u{f077}";
    pub const DOWN: &str = "\u{f078}";
    pub const ARROW_LEFT: &str = "\u{f060}";
    pub const ARROW_RIGHT: &str = "\u{f061}";
    pub const ARROW_UP: &str = "\u{f062}";
    pub const QUEUE: &str = "\u{f0cb}";
    pub const ELLIPSIS: &str = "\u{f141}";
    pub const EXPAND: &str = "\u{f065}";
    pub const ZOOM_IN: &str = "\u{f00e}";
    pub const COMPRESS: &str = "\u{f066}";
}

pub fn style(base: TextStyle, size: f32, weight: f32) -> TextStyle {
    TextStyle { size, weight, line_height: (size * 1.35).round(), ..base }
}

// The text roles. Everything else is the kit's: `ui` for words, `small` for captions, and their
// medium weights for the names of things.

/// What a page or a paper is called.
pub fn title(k: &Kit) -> TextStyle {
    style(k.ty.body_medium, if k.touch_controls() { 20.0 } else { 22.0 }, 660.0)
}

/// The name of a section.
pub fn section(k: &Kit) -> TextStyle {
    style(k.ty.ui_medium, 15.0, 650.0)
}

/// A paper's title where papers are listed.
pub fn item(k: &Kit) -> TextStyle {
    style(k.ty.ui_medium, 13.0, 600.0)
}

impl App {
    /// Change only reading surfaces. Keep Rune's two shared font slots on Open Mono.
    pub fn prose(&self, k: &Kit) -> TextStyle {
        match self.snap.config.prose_font {
            ProseFont::IbmPlexSans => {
                let size = k.text_size(16.0);
                TextStyle { family: rune::Family::Named("IBM Plex Sans"), size, line_height: size * 1.55, ..k.ty.body }
            }
            ProseFont::OpenMono => TextStyle { line_height: k.text_size(22.4), ..k.ty.body },
        }
    }

    pub fn lead(&self, k: &Kit) -> TextStyle {
        let body = self.prose(k);
        TextStyle { size: body.size + k.text_size(1.0), ..body }
    }

    pub fn excerpt(&self, k: &Kit) -> TextStyle {
        match self.snap.config.prose_font {
            ProseFont::IbmPlexSans => TextStyle { size: k.text_size(14.0), line_height: k.text_size(20.0), ..self.prose(k) },
            ProseFont::OpenMono => k.ty.small,
        }
    }

    /// Scoped to the notes and question editors, never search or settings fields.
    pub fn prose_editor(&self, k: &Kit) -> Kit {
        let mut editor = k.clone();
        let mut area = k.metrics.text_area.unwrap_or_else(|| rune_kit::TextAreaMetrics::kit(k));
        area.style = self.prose(k);
        editor.metrics.text_area = Some(area);
        editor
    }
}

/// Shared behavior for hand-built controls. Kit widgets already supply their own.
pub trait Control {
    fn keyboard(self, k: &Kit) -> El;
    fn touch_target(self, k: &Kit) -> El;
}

impl Control for El {
    fn keyboard(self, k: &Kit) -> El {
        self.focusable(true).press_on_return().focus_ring(2.0, 0.0, k.c.border_focus)
    }

    fn touch_target(self, k: &Kit) -> El {
        if k.touch_controls() { self.min_w(44.0).min_h(44.0) } else { self }
    }
}

/// Glyphs come in three sizes: beside small words, beside or as a control, and alone on an
/// empty page.
pub const GLYPH_SMALL: f32 = 10.0;
pub const GLYPH: f32 = 12.0;
pub const GLYPH_LARGE: f32 = 28.0;

pub fn glyph(size: f32, k: &Kit) -> TextStyle {
    style(k.ty.ui, size, 400.0)
}

/// A section's heading.
pub fn heading(words: impl Into<String>, k: &Kit) -> El {
    text(words.into()).font(section(k)).color(k.c.text_strong)
}

/// The sheet that sets something apart, laid out by `el` (a row or a column).
pub fn card(el: El, k: &Kit) -> El {
    el.w_full().gap(8.0).px(16.0).py(16.0).radius(k.radius.lg).fill(k.c.layer_01).border(1.0, k.c.border_weak)
}

/// An icon glyph in a fixed square so rows line up.
pub fn icon(glyph: &str, size: f32, color: Color, k: &Kit) -> El {
    row().size(size + 4.0, size + 4.0).center().a11y_hidden().child(text(glyph.to_owned()).font(style(k.ty.ui, size, 400.0)).color(color))
}

/// Status colour and glyph.
/// The icon for a reading state.
pub fn read_glyph(r: papyrus_core::ReadState) -> &'static str {
    match r {
        papyrus_core::ReadState::ToRead => g::BOOKMARK,
        papyrus_core::ReadState::Reading => g::EYE,
        papyrus_core::ReadState::Read => g::CHECK_CIRCLE,
        papyrus_core::ReadState::None => g::BOOK,
    }
}

pub fn status_look(s: Status, k: &Kit) -> (Color, &'static str) {
    match s {
        Status::Ready => (k.c.success.icon, g::CHECK),
        Status::NeedsPdf => (k.c.warning.icon, g::PDF),
        Status::Failed => (k.c.danger.icon, g::WARN),
        Status::Queued => (k.c.text_muted, g::CLOCK),
        Status::Fetching => (k.c.info.icon, g::DOWNLOAD),
        Status::Extracting => (k.c.info.icon, g::FILE_TEXT),
        Status::Summarizing => (k.c.text_accent, g::BULB),
        Status::Unread => (k.c.text_faint, g::SQUARE_O),
    }
}

/// A named control with a decorative glyph that readers should not pronounce.
pub fn action_chip(symbol: &str, name: &str, fg: Color, bg: Color, k: &Kit) -> El {
    row().min_h(24.0).touch_target(k).px(8.0).radius(12.0).fill(bg).items_center().gap(4.0)
        .label(name.to_owned())
        .child(icon(symbol, GLYPH_SMALL, fg, k))
        .child(text(name.to_owned()).font(k.ty.small).color(fg).truncate().shrink())
}

/// A small rounded label.
pub fn chip(label: &str, fg: Color, bg: Color, k: &Kit) -> El {
    row().min_h(24.0).px(8.0).radius(12.0).fill(bg).items_center().gap(4.0).child(text(label.to_owned()).font(k.ty.small).color(fg))
}

/// "2 minutes ago" style.
pub fn ago(then: i64) -> String {
    let d = (papyrus_core::db::now() - then).max(0);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86_399 => format!("{} h ago", d / 3600),
        86_400..=2_591_999 => format!("{} d ago", d / 86_400),
        _ => format!("{} mo ago", d / 2_592_000),
    }
}

/// A square, borderless button drawing a Nerd Font glyph. Attach `.on_press(..)`.
pub fn gbtn(glyph: &str, help: &str, k: &Kit) -> El {
    // A finger needs a bigger target than a pointer, and a glyph it can see around.
    let (side, glyph_size) = if k.touch_controls() { (44.0, 16.0) } else { (26.0, 12.0) };
    row()
        .size(side, side)
        .radius(6.0)
        .center()
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .role("button")
        .label(help.to_owned())
        .help(help.to_owned())
        .keyboard(k)
        .child(text(glyph.to_owned()).font(style(k.ty.ui, glyph_size, 400.0)).color(k.c.icon_muted).a11y_hidden())
}

/// The words a search or a followed topic is made of, lowercased, for [`mark`]: as the search
/// splits them, less the little words a topic's phrase carries ("of", "the").
pub fn terms(q: &str) -> Vec<String> {
    const LITTLE: [&str; 12] = ["a", "an", "and", "the", "of", "in", "on", "for", "to", "with", "by", "or"];
    let mut out: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .map(|w| w.trim_matches('-').to_lowercase())
        .filter(|w| w.chars().count() >= 2 && !LITTLE.contains(&w.as_str()))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Where `terms` start words in `s`, each run to the end of its word (the search matches by
/// prefix): byte ranges of `s`.
pub fn term_ranges(s: &str, terms: &[String]) -> Vec<std::ops::Range<usize>> {
    // An ASCII-lowercased copy keeps byte offsets those of `s`.
    let lower = s.to_ascii_lowercase();
    let word = |c: char| c.is_alphanumeric() || c == '-';
    let mut out = Vec::new();
    for t in terms {
        for (at, _) in lower.match_indices(t.as_str()) {
            if lower[..at].chars().next_back().is_some_and(word) {
                continue;
            }
            let end = lower[at..].char_indices().find(|(_, c)| !word(*c)).map_or(lower.len(), |(i, _)| at + i);
            out.push(at..end);
        }
    }
    out
}

/// Mark `terms` with the highlighter's yellow wherever they start a word in `el`'s texts.
pub fn mark(el: El, terms: &[String], k: &Kit) -> El {
    if terms.is_empty() {
        return el;
    }
    let (ink, _) = marker(k);
    el.highlight_texts(|s| term_ranges(s, terms).into_iter().map(|r| rune::TextHighlight::new(r, ink)).collect::<Vec<_>>())
}

#[cfg(test)]
mod mark_tests {
    use super::*;

    #[test]
    fn text_and_focus_contrast_on_paper_and_panels() {
        for dark in [false, true] {
            let k = kit(dark, false);
            let c = &k.c;
            for bg in [c.page, c.layer_01, c.layer_02, c.layer_03, c.layer_04, selected(&k)] {
                assert_eq!(bg.a, 1.0);
                let contrast = |ink: Color| {
                    let a = ink.luminance() * ink.a + bg.luminance() * (1.0 - ink.a);
                    let b = bg.luminance();
                    (a.max(b) + 0.05) / (a.min(b) + 0.05)
                };
                for ink in [c.text_base, c.text_muted, c.text_faint, c.text_accent] {
                    assert!(contrast(ink) >= 4.5, "{ink:?} on {bg:?}: {}", contrast(ink));
                }
                for ink in [c.border_focus, c.icon_muted, c.icon_faint] {
                    assert!(contrast(ink) >= 3.0, "{ink:?} on {bg:?}: {}", contrast(ink));
                }
            }
        }
    }

    #[test]
    fn a_little_ink_stays_dark() {
        assert_eq!(tint(0x161b22, 0xdfe4ec, 0.085), Color::srgb_u8(39, 44, 51));
        assert_eq!(tint(0x161b22, 0xdfe4ec, 0.0), Color::srgb(0x161b22));
    }

    #[test]
    fn marks_whole_words_from_their_start() {
        let t = terms("shrink of the DISPERSION");
        assert_eq!(t, ["dispersion", "shrink"]);
        let s = "Shrinkage of dispersions; preshrink stays.";
        let got: Vec<&str> = term_ranges(s, &t).into_iter().map(|r| &s[r]).collect();
        assert_eq!(got, ["dispersions", "Shrinkage"]);
    }
}
