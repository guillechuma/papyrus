//! Fingers on the PDF. The viewer is made for a mouse and a trackpad: a drag selects text, and any
//! scroll ends a pinch. Here one finger scrolls and goes on after a flick, two zoom, a finger held
//! still selects words, and a tap opens a link. A mouse or a trackpad still goes to the viewer.

use crate::state::App;
use reader_rune_view::reader_core::selection::{Granularity, Selection};
use reader_rune_view::reader_core::{LinkTarget, NamedAction};
use reader_rune_view::{Fit, MAX_ZOOM, MIN_ZOOM, PdfView, PdfViewEvent};
use rune::{Drag, El, Phase, TouchEvent, TouchPhase, Tx};
use std::collections::VecDeque;
use std::time::Duration;

/// How far a finger moves, in points, before it scrolls.
const SLOP: f32 = 8.0;
/// Seconds a finger is held still before it selects.
const HOLD: f64 = 0.45;
/// How fast a flick slows down, per second: iOS keeps 0.998 of the speed each millisecond.
const FRICTION: f32 = 2.0;
/// Points per second under which a flick stops, and under which a finger lifting is not one.
const STOP: f32 = 20.0;
const FLICK: f32 = 150.0;
/// The screen's left edge, where a swipe goes back.
const EDGE: f32 = 24.0;
/// The finger the edge's strip follows; the system's are addresses.
const EDGE_FINGER: u64 = u64::MAX;

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    #[default]
    Idle,
    /// Down, and not yet a scroll or a selection. `stopped`: it stopped a flick, so it is no tap.
    Pending { stopped: bool },
    /// Scrolling, along the axes it began on.
    Pan([bool; 2]),
    Pinch,
    Select,
}

/// What the fingers on the PDF are doing.
#[derive(Default)]
pub struct PdfTouch {
    mode: Mode,
    /// The fingers down that count, at most two, and where they are.
    fingers: Vec<(u64, [f32; 2])>,
    origin: [f32; 2],
    /// When the finger went down, on the app's clock.
    since: Option<f64>,
    /// Where the finger was in the last tenth of a second.
    trail: VecDeque<(f64, [f32; 2])>,
    /// Points per second a flick still scrolls, and when it last did.
    speed: [f32; 2],
    stepped: Option<f64>,
    /// The part of a scroll smaller than the screen's pixels, for the next one.
    rest: [f32; 2],
}

impl PdfTouch {
    /// One finger's event at `at`, in the viewer's points. Returns whether the view must be built again.
    fn event(&mut self, pdf: &mut PdfView, id: u64, phase: TouchPhase, at: [f32; 2], time: f64, tx: &mut Tx) -> bool {
        match phase {
            TouchPhase::Started => self.down(pdf, id, at, time, tx),
            TouchPhase::Moved => self.moved(pdf, id, at, time, tx),
            TouchPhase::Ended | TouchPhase::Cancelled => self.up(pdf, id, at, time, phase == TouchPhase::Cancelled, tx),
        }
    }

    fn down(&mut self, pdf: &mut PdfView, id: u64, at: [f32; 2], time: f64, tx: &mut Tx) -> bool {
        match self.fingers.len() {
            0 => {
                let stopped = self.speed != [0.0; 2];
                *self = PdfTouch { mode: Mode::Pending { stopped }, fingers: vec![(id, at)], origin: at, ..Default::default() };
                self.trail.push_back((time, at));
                // The poll times the hold.
                tx.wake_after(Duration::ZERO);
                false
            }
            1 if self.mode != Mode::Select => {
                settle(pdf, tx);
                self.fingers.push((id, at));
                self.mode = Mode::Pinch;
                true
            }
            _ => false,
        }
    }

    fn moved(&mut self, pdf: &mut PdfView, id: u64, at: [f32; 2], time: f64, tx: &mut Tx) -> bool {
        let Some(i) = self.fingers.iter().position(|(f, _)| *f == id) else { return false };
        let was = std::mem::replace(&mut self.fingers[i].1, at);
        match self.mode {
            Mode::Pending { .. } => {
                self.track(time, at);
                let [dx, dy] = [(at[0] - self.origin[0]).abs(), (at[1] - self.origin[1]).abs()];
                if dx.hypot(dy) > SLOP {
                    // A scroll nearly along one axis keeps to it: a column stays in place.
                    self.mode = Mode::Pan([dx * 2.0 >= dy, dy * 2.0 >= dx]);
                }
                false
            }
            Mode::Pan([x, y]) => {
                self.track(time, at);
                self.scroll(pdf, [if x { was[0] - at[0] } else { 0.0 }, if y { was[1] - at[1] } else { 0.0 }]).0
            }
            Mode::Pinch => {
                let other = self.fingers[1 - i].1;
                let mid = |p: [f32; 2]| [(p[0] + other[0]) / 2.0, (p[1] + other[1]) / 2.0];
                let span = |p: [f32; 2]| (p[0] - other[0]).hypot(p[1] - other[1]).max(16.0);
                zoom(pdf, span(at) / span(was), mid(was), mid(at));
                // The viewer draws the pages sharp once the fingers rest.
                tx.wake_after(Duration::from_millis(60));
                false
            }
            Mode::Select => select(pdf, at, true),
            Mode::Idle => false,
        }
    }

    fn up(&mut self, pdf: &mut PdfView, id: u64, at: [f32; 2], time: f64, cancelled: bool, tx: &mut Tx) -> bool {
        let Some(i) = self.fingers.iter().position(|(f, _)| *f == id) else { return false };
        self.fingers.remove(i);
        match std::mem::take(&mut self.mode) {
            Mode::Pinch => {
                settle(pdf, tx);
                // Zoomed all the way out it fits the width again, whichever way the phone turns.
                let fits = pdf.view().fit_zoom(Fit::Width, pdf.viewport());
                if fits.is_some_and(|z| (pdf.zoom() / z - 1.0).abs() < 0.01) {
                    pdf.view_mut().fit = Fit::Width;
                }
                // The finger still down scrolls on.
                self.mode = Mode::Pan([true; 2]);
                self.trail.clear();
                true
            }
            _ if cancelled => true,
            Mode::Pending { stopped: false } => tap(pdf, at, tx),
            Mode::Pan([x, y]) => {
                let [vx, vy] = self.flick(time);
                self.speed = [if x { vx } else { 0.0 }, if y { vy } else { 0.0 }];
                if self.speed[0].hypot(self.speed[1]) < FLICK {
                    self.speed = [0.0; 2];
                } else {
                    tx.wake_after(Duration::ZERO);
                }
                true
            }
            _ => true,
        }
    }

    /// What goes on between events: a held finger selects, a flick scrolls on.
    pub fn poll(&mut self, pdf: &mut PdfView, now: f64, tx: &mut Tx) -> bool {
        if matches!(self.mode, Mode::Pending { .. }) {
            let due = *self.since.get_or_insert(now) + HOLD;
            if now < due {
                tx.wake_at(due);
                return false;
            }
            if !select(pdf, self.origin, false) {
                return false;
            }
            self.mode = Mode::Select;
            return true;
        }
        if self.speed == [0.0; 2] {
            return false;
        }
        let dt = (now - self.stepped.replace(now).unwrap_or(now)).clamp(0.0, 0.1) as f32;
        // Exact for any frame rate.
        let left = (-FRICTION * dt).exp();
        let by = self.speed.map(|v| v / FRICTION * (1.0 - left));
        let (changed, stuck) = self.scroll(pdf, by);
        for (v, stuck) in self.speed.iter_mut().zip(stuck) {
            *v = if stuck { 0.0 } else { *v * left };
        }
        if self.speed[0].hypot(self.speed[1]) < STOP {
            self.speed = [0.0; 2];
        } else {
            tx.wake_after(Duration::ZERO);
        }
        changed
    }

    /// Scroll by `by` points: whether other pages show, and which axes are at their end.
    fn scroll(&mut self, pdf: &mut PdfView, by: [f32; 2]) -> (bool, [bool; 2]) {
        let want = [by[0] + self.rest[0], by[1] + self.rest[1]];
        let from = pdf.scroll();
        let changed = pdf.scroll_by(want[0], want[1]);
        let to = pdf.scroll();
        let left = [want[0] - (to[0] - from[0]), want[1] - (to[1] - from[1])];
        let stuck = left.map(|l| l.abs() > 1.0);
        self.rest = [if stuck[0] { 0.0 } else { left[0] }, if stuck[1] { 0.0 } else { left[1] }];
        (changed, stuck)
    }

    fn track(&mut self, time: f64, at: [f32; 2]) {
        self.trail.push_back((time, at));
        while self.trail.front().is_some_and(|(t, _)| time - t > 0.1) {
            self.trail.pop_front();
        }
    }

    /// The speed the finger lifted at, as the scroll it asks for; none if it had stopped.
    fn flick(&self, time: f64) -> [f32; 2] {
        let (Some((t0, a)), Some((t1, b))) = (self.trail.front(), self.trail.back()) else { return [0.0; 2] };
        let dt = (t1 - t0) as f32;
        if time - t1 > 0.06 || dt < 0.01 {
            return [0.0; 2];
        }
        [(a[0] - b[0]) / dt, (a[1] - b[1]) / dt].map(|v| v.clamp(-8000.0, 8000.0))
    }
}

/// Zoom by `by` with what was under `from` now under `to`. The viewer lays the pages out again, and
/// draws them sharp, when it settles.
fn zoom(pdf: &mut PdfView, by: f32, from: [f32; 2], to: [f32; 2]) {
    let (vp, scale) = (pdf.viewport(), pdf.display_scale());
    let v = pdf.view_mut();
    if v.layout.is_empty() {
        return;
    }
    let z = v.layout.zoom;
    let least = v.fit_zoom(Fit::Width, vp).unwrap_or(MIN_ZOOM).min(z);
    let (f0, off) = (v.pinch, v.offset.get());
    let f1 = (f0 * by).clamp(least / z, MAX_ZOOM / z);
    let free = [to[0] - f1 * (from[0] - off[0]) / f0, to[1] - f1 * (from[1] - off[1]) / f0];
    let (_, _, at) = v.pinched(f1, free, to, vp, scale);
    v.offset.snap([free[0] + at[0] - to[0], free[1] + at[1] - to[1]]);
    v.pinch = f1;
    v.scale.set(f1);
    v.unscale.set(1.0 / f1);
    v.pinch_at = Some((rune::time::Instant::now(), to));
}

/// End a zoom now rather than in the viewer's own time: a scroll would undo it.
fn settle(pdf: &mut PdfView, tx: &mut Tx) {
    if let Some((at, _)) = &mut pdf.view_mut().pinch_at {
        *at = at.checked_sub(Duration::from_millis(100)).unwrap_or(*at);
        pdf.poll(tx);
    }
}

/// Select the word at `at`, or carry the selection on to there.
fn select(pdf: &mut PdfView, at: [f32; 2], extend: bool) -> bool {
    let Some(doc) = pdf.document().cloned() else { return false };
    let Some((page, pt)) = pdf.view().hit_page(at[0], at[1]) else { return false };
    let Ok(text) = doc.text_page(page) else { return false };
    let old = pdf.selection();
    let new = if extend {
        old.map(|mut s| {
            s.extend(&text, text.caret_at(pt));
            s
        })
    } else {
        text.char_near(pt).map(|i| Selection::start(&text, i, Granularity::Word))
    };
    if new.is_none() || new == old {
        return false;
    }
    pdf.view_mut().selection = new;
    true
}

/// A tap: lets go of a selection, or opens the link under it.
fn tap(pdf: &mut PdfView, at: [f32; 2], tx: &mut Tx) -> bool {
    if pdf.selection().is_some() {
        pdf.clear_selection();
        return true;
    }
    let Some(doc) = pdf.document().cloned() else { return false };
    let page = pdf.current_page();
    match pdf.view_mut().link_at(&doc, at[0], at[1]).map(|l| l.target) {
        Some(LinkTarget::Page { page, top }) => pdf.go_to_page_top(page, top),
        Some(LinkTarget::Named(NamedAction::NextPage)) => pdf.go_to_page(page + 1),
        Some(LinkTarget::Named(NamedAction::PrevPage)) => pdf.go_to_page(page.saturating_sub(1)),
        Some(LinkTarget::Named(NamedAction::FirstPage)) => pdf.go_to_page(0),
        Some(LinkTarget::Named(NamedAction::LastPage)) => pdf.go_to_page(pdf.page_count().saturating_sub(1)),
        Some(LinkTarget::Uri(url)) => drop(open_link(&url, tx)),
        _ => return false,
    }
    true
}

/// Open a PDF's link to the web, or to an e-mail address; Rune refuses any other kind. PDFs often
/// leave out the `https://`.
fn open_link(url: &str, tx: &mut Tx) -> Result<(), rune::OpenUrlError> {
    let url = url.trim();
    if url.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("www.")) { tx.open_url(&format!("https://{url}")) } else { tx.open_url(url) }
}

/// What the viewer tells of a pointer's doings: a click on a link that leaves the PDF.
pub fn on_view_event(s: &mut App, ev: PdfViewEvent, tx: &mut Tx) {
    if let PdfViewEvent::LinkClicked { target: LinkTarget::Uri(url), .. } = ev
        && open_link(&url, tx).is_err()
    {
        s.notify(format!("Can't open this link: {url}"), true);
    }
}

/// `view`, the PDF viewer keyed `key`, for fingers too. With `back`, a swipe from the left edge is
/// left to the screens: it goes back.
pub fn fingers(view: El, key: &str, back: bool) -> El {
    let focus = format!("{key}-viewport");
    let pane = rune::col().key("pdf-touch").w_full().grow(1.0).min_h(0.0).child(view).on_touch(move |s: &mut App, e: TouchEvent, tx: &mut Tx| {
        if e.phase == TouchPhase::Started {
            if back && e.window_x < EDGE && s.pdf_touch.fingers.is_empty() {
                return false;
            }
            tx.focus(&focus, false);
        }
        if !s.pdf_touch.event(&mut s.pdf, e.id, e.phase, [e.x, e.y], e.time, tx) {
            tx.live_only();
        }
        true
    });
    // A mouse resting on a link sees where it leads.
    let pane = pane
        .on_pointer_move_local(|s: &mut App, p, tx: &mut Tx| {
            let was = s.pdf_link.as_ref().map(|l| l.at);
            s.point_at_pdf((!p.pressing).then_some([p.x, p.y]));
            if s.pdf_link.as_ref().map(|l| l.at) == was {
                tx.live_only();
            }
        })
        .on_hover_change(|s: &mut App, inside: bool, _: &mut Tx| {
            if !inside {
                s.point_at_pdf(None);
            }
        });
    if !back {
        return pane;
    }
    // Along the edge a drag up or down still scrolls.
    pane.child(rune::el().key("pdf-edge").absolute(0.0, 0.0).w(EDGE).h_full().on_drag(|s: &mut App, d: &mut Drag, tx: &mut Tx| {
        let phase = match d.phase {
            Phase::Down => TouchPhase::Started,
            Phase::Move => TouchPhase::Moved,
            Phase::Up if d.cancelled() => TouchPhase::Cancelled,
            Phase::Up => TouchPhase::Ended,
        };
        if !s.pdf_touch.event(&mut s.pdf, EDGE_FINGER, phase, [d.x, d.y], d.time, tx) {
            tx.live_only();
        }
    }))
}

#[cfg(test)]
mod tests {
    use crate::state::{App, Tab};
    use crate::worker::Snapshot;
    use papyrus_core::{Paper, Status};
    use rune::{Env, Runtime, TouchPhase};

    /// A PDF of `pages` pages, each full of lines of text.
    fn pdf(pages: usize) -> Vec<u8> {
        let lines: String = (0..50).map(|i| format!("BT /F1 12 Tf 72 {} Td (Several words stand on line number {i} here) Tj ET\n", 740 - i * 14)).collect();
        let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 5 + i)).collect();
        let mut objs = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            format!("<< /Type /Pages /Kids [{}] /Count {pages} >>", kids.join(" ")),
            format!("<< /Length {} >>\nstream\n{lines}\nendstream", lines.len() + 1),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        // Each page has a link to page 3 at its middle, and under it one to the web.
        objs.extend((0..pages).map(|_| {
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 3 0 R /Resources << /Font << /F1 4 0 R >> >> /Annots [<< /Type /Annot /Subtype /Link /Rect [72 400 540 420] /Dest [7 0 R /Fit] >> << /Type /Annot /Subtype /Link /Rect [72 300 540 320] /A << /S /URI /URI (www.example.org/paper) >> >>] >>".to_string()
        }));
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }

    /// The app on a phone, a paper's PDF open, and a clock.
    struct Phone {
        rt: Runtime<App>,
        now: f64,
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.rt.state.root);
        }
    }

    impl Phone {
        fn new(name: &str) -> Self {
            Self::sized(name, (393.0, 852.0))
        }

        fn sized(name: &str, size: (f32, f32)) -> Self {
            let root = std::env::temp_dir().join(format!("papyrus-touch-{name}-{}", std::process::id()));
            std::fs::create_dir_all(root.join("pdfs")).unwrap();
            std::fs::write(root.join("pdfs/a.pdf"), pdf(8)).unwrap();
            let paper = Paper { id: 1, key: "a".into(), title: "A".into(), pdf: Some("pdfs/a.pdf".into()), status: Status::Ready, ..Paper::default() };
            let mut s = App::new(root, Snapshot { papers: vec![paper], ..Snapshot::default() });
            s.pdf.set_fit(reader_rune_view::Fit::Width);
            s.open_paper(1);
            s.tab = Tab::Pdf;
            let mut p = Phone { rt: Runtime::new(s, crate::ui::view, size, Env::new(false, 3.0)), now: 0.0 };
            p.wait(1.5);
            assert_eq!(p.rt.state.pdf.page_count(), 8);
            p
        }

        fn frame(&mut self) {
            self.now += 1.0 / 60.0;
            let now = self.now;
            self.rt.update(|s, tx| {
                crate::poll(s, now, tx);
            });
            self.rt.frame(1.0 / 60.0);
        }

        fn wait(&mut self, secs: f64) {
            for _ in 0..(secs * 60.0) as usize {
                self.frame();
            }
        }

        fn touch(&mut self, id: u64, phase: TouchPhase, x: f32, y: f32) {
            let now = self.now;
            self.rt.touch(id, phase, x, y, now);
        }

        /// One finger from `a` to `b` in `steps` frames, and up.
        fn drag(&mut self, a: (f32, f32), b: (f32, f32), steps: usize) {
            self.touch(1, TouchPhase::Started, a.0, a.1);
            self.frame();
            for i in 1..=steps {
                let t = i as f32 / steps as f32;
                self.touch(1, TouchPhase::Moved, a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                self.frame();
            }
            self.touch(1, TouchPhase::Ended, b.0, b.1);
            self.frame();
        }

        /// Two fingers around `(200, 500)`, from `from` to `to` points apart, one moving at a time.
        fn pinch(&mut self, from: f32, to: f32) {
            self.touch(1, TouchPhase::Started, 200.0, 500.0 - from / 2.0);
            self.touch(2, TouchPhase::Started, 200.0, 500.0 + from / 2.0);
            self.frame();
            for i in 1..=20 {
                let d = (from + (to - from) * i as f32 / 20.0) / 2.0;
                self.touch(1, TouchPhase::Moved, 200.0, 500.0 - d);
                self.touch(2, TouchPhase::Moved, 200.0, 500.0 + d);
                self.frame();
            }
            self.touch(2, TouchPhase::Ended, 200.0, 500.0 + to / 2.0);
            self.touch(1, TouchPhase::Ended, 200.0, 500.0 - to / 2.0);
            self.frame();
        }

        fn scroll(&self) -> [f32; 2] {
            self.rt.state.pdf.scroll()
        }
    }

    #[test]
    fn a_finger_scrolls_the_pdf_and_selects_nothing() {
        let mut p = Phone::new("scroll");
        p.drag((200.0, 700.0), (200.0, 400.0), 30);
        assert!((250.0..=320.0).contains(&p.scroll()[1]), "scrolled {:?}", p.scroll());
        assert_eq!(p.rt.state.pdf.selected_text(), None);
    }

    #[test]
    fn two_fingers_zoom_the_pdf() {
        let mut p = Phone::new("pinch");
        let before = p.rt.state.pdf.zoom();
        p.pinch(100.0, 250.0);
        p.wait(0.5);
        let by = p.rt.state.pdf.zoom() / before;
        assert!((2.2..=2.8).contains(&by), "zoomed by {by}");
    }

    #[test]
    fn a_pinch_can_begin_while_scrolling_and_zooms_back_out_to_the_width() {
        let mut p = Phone::new("midway");
        let before = p.rt.state.pdf.zoom();
        p.touch(1, TouchPhase::Started, 200.0, 600.0);
        p.frame();
        for i in 1..=10 {
            p.touch(1, TouchPhase::Moved, 200.0, 600.0 - i as f32 * 5.0);
            p.frame();
        }
        assert!(p.scroll()[1] > 30.0);
        p.touch(2, TouchPhase::Started, 200.0, 650.0);
        for i in 1..=10 {
            p.touch(2, TouchPhase::Moved, 200.0, 650.0 + i as f32 * 10.0);
            p.frame();
        }
        p.touch(2, TouchPhase::Ended, 200.0, 750.0);
        p.frame();
        let by = p.rt.state.pdf.zoom() / before;
        assert!((1.8..=2.2).contains(&by), "zoomed by {by}");
        // The finger left scrolls on, and the zoom stays.
        let at = p.scroll()[1];
        for i in 1..=10 {
            p.touch(1, TouchPhase::Moved, 200.0, 550.0 - i as f32 * 5.0);
            p.frame();
        }
        assert!((45.0..=55.0).contains(&(p.scroll()[1] - at)), "scrolled {}", p.scroll()[1] - at);
        p.touch(1, TouchPhase::Ended, 200.0, 500.0);
        p.wait(3.0);
        assert!((p.rt.state.pdf.zoom() / before - by).abs() < 0.01);
        p.pinch(300.0, 60.0);
        assert!((p.rt.state.pdf.zoom() / before - 1.0).abs() < 0.01, "no smaller than the width");
        assert_eq!(p.rt.state.pdf.fit(), reader_rune_view::Fit::Width);
    }

    #[test]
    fn a_pinch_keeps_what_is_between_the_fingers_there() {
        let mut p = Phone::new("anchor");
        p.drag((200.0, 700.0), (200.0, 300.0), 40);
        p.wait(3.0);
        let top = p.rt.state.pdf.bounds()[1];
        let under = |p: &Phone| p.rt.state.pdf.view().hit_page(200.0, 500.0 - top).unwrap();
        let before = under(&p);
        p.pinch(100.0, 250.0);
        let after = under(&p);
        assert_eq!(before.0, after.0);
        assert!((before.1.x - after.1.x).abs() < 3.0 && (before.1.y - after.1.y).abs() < 3.0, "{before:?} became {after:?}");
    }

    #[test]
    fn a_flick_scrolls_on_until_a_finger_stops_it() {
        let mut p = Phone::new("flick");
        p.drag((200.0, 700.0), (200.0, 500.0), 8);
        let lifted = p.scroll()[1];
        p.wait(0.3);
        let on = p.scroll()[1];
        assert!(on > lifted + 100.0, "{lifted} then {on}");
        p.touch(1, TouchPhase::Started, 200.0, 500.0);
        p.frame();
        let caught = p.scroll()[1];
        p.wait(0.2);
        p.touch(1, TouchPhase::Ended, 200.0, 500.0);
        p.wait(1.0);
        assert_eq!(p.scroll()[1], caught);
    }

    #[test]
    fn a_held_finger_selects_words_and_a_tap_lets_them_go() {
        let mut p = Phone::new("hold");
        p.touch(1, TouchPhase::Started, 150.0, 400.0);
        p.wait(0.7);
        let word = p.rt.state.pdf.selected_text().unwrap();
        assert!(!word.trim().is_empty() && !word.trim().contains(' '), "{word:?}");
        p.touch(1, TouchPhase::Moved, 190.0, 460.0);
        p.frame();
        p.touch(1, TouchPhase::Ended, 190.0, 460.0);
        p.wait(0.2);
        assert!(p.rt.state.pdf.selected_text().unwrap().len() > word.len() + 10);
        assert_eq!(p.scroll(), [0.0, 0.0]);
        p.drag((150.0, 400.0), (150.0, 400.0), 1);
        assert_eq!(p.rt.state.pdf.selected_text(), None);
    }

    #[test]
    fn a_tap_opens_a_link() {
        let mut p = Phone::new("link");
        let v = p.rt.state.pdf.view();
        let r = v.layout.page_rect(0);
        let [left, top, ..] = p.rt.state.pdf.bounds();
        // The middle of the link's box on the first page.
        let at = (left + r.x0 + r.width() * 0.5, top + r.y0 + r.height() * (792.0 - 410.0) / 792.0);
        p.drag(at, at, 1);
        p.wait(0.2);
        assert_eq!(p.rt.state.pdf.current_page(), 2);
    }

    fn press(p: &mut Phone, key: rune::Key, shift: bool) {
        let cmd = matches!(key, rune::Key::Command(_));
        p.rt.key(rune::KeyEvent { key, mods: rune::Mods { cmd, shift, ..Default::default() } });
        p.frame();
    }

    /// Until the search has ended: it runs on a thread of its own.
    fn searched(p: &mut Phone) {
        for _ in 0..500 {
            p.frame();
            if p.rt.state.pdf.search_done() {
                return p.wait(0.1);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the search didn't end");
    }

    #[test]
    fn back_returns_from_a_link_to_where_it_was() {
        let mut p = Phone::new("back");
        p.rt.on_key = Some(crate::keys::on_key);
        assert!(!p.rt.state.pdf.can_back(), "opening a PDF is not leaving a place");
        p.drag((200.0, 700.0), (200.0, 660.0), 10);
        // Until it stands still: a tap on a gliding page only stops it.
        p.wait(3.0);
        let left = p.scroll();
        let v = p.rt.state.pdf.view();
        let r = v.layout.page_rect(0);
        let [x, top, ..] = p.rt.state.pdf.bounds();
        let at = (x + r.x0 + r.width() * 0.5, top + r.y0 - left[1] + r.height() * (792.0 - 410.0) / 792.0);
        p.drag(at, at, 1);
        p.wait(0.2);
        assert_eq!(p.rt.state.pdf.current_page(), 2);
        press(&mut p, rune::Key::Command('['), false);
        assert!((p.scroll()[1] - left[1]).abs() < 1.0, "{:?} is not {left:?}", p.scroll());
        press(&mut p, rune::Key::Command(']'), false);
        assert_eq!(p.rt.state.pdf.current_page(), 2);
    }

    #[test]
    fn a_page_opened_from_a_reading_has_nowhere_to_go_back_to() {
        let mut p = Phone::new("fresh");
        p.rt.state.pdf_for = None;
        p.rt.state.show_page(4);
        assert!(!p.rt.state.pdf.can_back());
        // Once it is open, another page is left for the next.
        p.rt.state.show_page(6);
        assert!(p.rt.state.pdf.can_back());
    }

    #[test]
    fn finding_words_steps_through_the_pdf_and_esc_ends_it() {
        let mut p = Phone::new("find");
        p.rt.on_key = Some(crate::keys::on_key);
        press(&mut p, rune::Key::Command('f'), false);
        assert!(p.rt.state.pdf_find.is_some());
        for c in "number 37".chars() {
            press(&mut p, rune::Key::Text(c.to_string()), false);
        }
        assert_eq!(p.rt.state.pdf_find.as_ref().unwrap().text, "number 37");
        searched(&mut p);
        assert_eq!(p.rt.state.pdf_find_says(), "1 of 8");
        let first = p.scroll()[1];
        press(&mut p, rune::Key::Enter, false);
        assert_eq!(p.rt.state.pdf_find_says(), "2 of 8");
        let layout = &p.rt.state.pdf.view().layout;
        let page = layout.page_rect(1).y0 - layout.page_rect(0).y0;
        assert!((p.scroll()[1] - first - page).abs() < 2.0, "the same line a page on: {first} then {:?}", p.scroll());
        press(&mut p, rune::Key::Command('g'), false);
        assert_eq!(p.rt.state.pdf_find_says(), "3 of 8");
        press(&mut p, rune::Key::Enter, true);
        press(&mut p, rune::Key::Command('g'), true);
        assert_eq!(p.rt.state.pdf_find_says(), "1 of 8");
        press(&mut p, rune::Key::Text("x".into()), false);
        searched(&mut p);
        assert_eq!(p.rt.state.pdf_find_says(), "Not found");
        press(&mut p, rune::Key::Escape, false);
        assert!(p.rt.state.pdf_find.is_none() && p.rt.state.pdf.search_query().is_empty());
        assert!(p.rt.state.paper_open, "Esc closed the bar, not the paper");
        // Elsewhere, the same keys look in the library.
        p.rt.state.tab = Tab::Overview;
        press(&mut p, rune::Key::Command('f'), false);
        assert!(p.rt.state.pdf_find.is_none());
    }

    #[test]
    fn the_contents_lead_to_a_section() {
        use papyrus_core::contents::{Contents, Section, Table};
        let mut p = Phone::new("contents");
        p.rt.on_key = Some(crate::keys::on_key);
        press(&mut p, rune::Key::Text("i".into()), false);
        assert!(p.rt.state.contents_open);
        let section = |title: &str, page| Section { title: title.into(), depth: 0, page, top: Some(100.0) };
        let table = Table { label: "Table 1".into(), caption: "Table 1. Sizes".into(), page: 1, top: 50.0, rows: vec![vec!["a".into(), "b,c".into()]] };
        assert_eq!(table.about(), "Sizes");
        p.rt.state.contents = Some((1, Ok(Contents { sections: vec![section("Methods", 2), section("Results", 5)], tables: vec![table] })));
        p.wait(0.2);
        p.rt.update(|s, tx| s.copy_table(0, tx));
        assert!(p.rt.state.toast.as_ref().is_some_and(|(t, wrong)| t.starts_with("Copied Table 1 as CSV: 1 × 2 cells") && !wrong));
        // A section's row: it goes there, and the PDF is back.
        p.rt.update(|s, _| s.go_to_place(5, Some(100.0)));
        p.wait(0.5);
        assert!(!p.rt.state.contents_open);
        assert_eq!(p.rt.state.pdf.current_page(), 5);
        press(&mut p, rune::Key::Command('['), false);
        assert_eq!(p.rt.state.pdf.current_page(), 0, "back to where it was");
        press(&mut p, rune::Key::Text("i".into()), false);
        // Going back from the paper leaves no list to come back to.
        press(&mut p, rune::Key::Escape, false);
        p.wait(0.5);
        assert!(!p.rt.state.paper_open && !p.rt.state.contents_open);
    }

    #[test]
    fn the_contents_stay_beside_the_pdf_until_esc() {
        let mut p = Phone::sized("beside", (1360.0, 860.0));
        p.rt.on_key = Some(crate::keys::on_key);
        p.wait(0.5);
        let was = p.rt.state.pdf.viewport()[0];
        press(&mut p, rune::Key::Text("i".into()), false);
        p.wait(0.5);
        assert!((was - p.rt.state.pdf.viewport()[0] - 264.0).abs() < 2.0, "the PDF gives it room");
        p.rt.update(|s, _| s.go_to_place(4, None));
        p.wait(0.3);
        assert!(p.rt.state.contents_open && p.rt.state.pdf.current_page() == 4);
        press(&mut p, rune::Key::Escape, false);
        assert!(!p.rt.state.contents_open && p.rt.state.paper_open, "Esc closed the list, not the paper");
    }

    #[test]
    fn a_link_in_the_pdf_shows_where_it_leads() {
        let mut p = Phone::sized("leads", (1360.0, 860.0));
        let r = p.rt.state.pdf.view().layout.page_rect(0);
        let [left, top, ..] = p.rt.state.pdf.bounds();
        let at = (left + r.x0 + r.width() * 0.5, top + r.y0 + r.height() * (792.0 - 410.0) / 792.0);
        p.rt.pointer_move(at.0, at.1);
        p.wait(0.2);
        assert!(p.rt.state.pdf_link.is_some() && p.rt.state.pdf_link_loading.is_none(), "not before the pointer rests");
        let [x, y, w, h] = p.rt.state.pdf_link_rect(p.rt.state.pdf_link.as_ref().unwrap());
        assert!(x < at.0 && at.0 < x + w && y < at.1 && at.1 < y + h, "the card stands by the link");
        p.wait(0.3);
        let l = p.rt.state.pdf_link.as_ref().unwrap();
        assert_eq!((l.link.from, l.link.page), (0, 2));
        assert_eq!(p.rt.state.pdf_link_loading, Some(l.at));
        // Scrolled away under a still pointer, and then the pointer gone.
        p.rt.state.pdf.scroll_by(0.0, 200.0);
        p.wait(0.1);
        assert!(p.rt.state.pdf_link.is_none());
        p.rt.state.pdf.scroll_by(0.0, -200.0);
        p.wait(0.1);
        p.rt.pointer_move(at.0 + 1.0, at.1);
        p.frame();
        assert!(p.rt.state.pdf_link.is_some());
        p.rt.pointer_leave();
        p.frame();
        assert!(p.rt.state.pdf_link.is_none());
    }

    #[test]
    fn a_link_to_the_web_opens_by_finger_and_by_mouse() {
        let mut p = Phone::new("web");
        let r = p.rt.state.pdf.view().layout.page_rect(0);
        let [left, top, ..] = p.rt.state.pdf.bounds();
        let at = (left + r.x0 + r.width() * 0.5, top + r.y0 + r.height() * (792.0 - 310.0) / 792.0);
        p.drag(at, at, 1);
        assert_eq!(p.rt.take_url_requests(), ["https://www.example.org/paper"]);
        p.rt.pointer_move(at.0, at.1);
        p.frame();
        p.rt.pointer_down(at.0, at.1);
        p.frame();
        p.rt.pointer_up(at.0, at.1);
        p.frame();
        assert_eq!(p.rt.take_url_requests(), ["https://www.example.org/paper"]);
        // What isn't for a browser is refused, and said.
        let event = reader_rune_view::PdfViewEvent::LinkClicked { page: 0, target: super::LinkTarget::Uri("file:///etc/hosts".into()) };
        p.rt.update(|s, tx| super::on_view_event(s, event.clone(), tx));
        p.frame();
        assert!(p.rt.take_url_requests().is_empty() && p.rt.state.toast.is_some());
    }

    #[test]
    fn the_left_edge_still_goes_back_and_scrolls() {
        let mut p = Phone::new("edge");
        p.drag((10.0, 700.0), (10.0, 500.0), 30);
        assert!(p.scroll()[1] > 150.0, "scrolled {:?}", p.scroll());
        assert_eq!(p.rt.state.pdf.selected_text(), None);
        assert!(p.rt.state.paper_open);
        p.drag((5.0, 500.0), (300.0, 500.0), 12);
        p.wait(1.0);
        assert!(!p.rt.state.paper_open, "the swipe left the paper");
    }
}
