//! Merging two edits of the same text, line by line: what each side changed since the text both
//! started from. Where both changed the same lines, both versions stay, so nothing written is lost.

use std::ops::Range;

/// Two edits as one text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    /// Both had changed the same lines, and both versions are in the text.
    pub kept_both: bool,
}

/// Above this many pairs of lines to compare, what changed counts as one piece.
const MOST_PAIRS: usize = 4_000_000;

/// A run of base lines, and the lines of the edited text in their place.
type Hunk = (Range<usize>, Range<usize>);

/// Bring what changed from `base` to `mine` into `theirs`, which was `base` once too.
pub fn merge(base: &str, theirs: &str, mine: &str) -> Merged {
    let whole = |text: &str| Merged { text: text.to_string(), kept_both: false };
    if theirs == base || theirs == mine {
        return whole(mine);
    }
    if mine == base {
        return whole(theirs);
    }
    let [b, t, m] = [base, theirs, mine].map(|s| s.split('\n').collect::<Vec<_>>());
    let (ht, hm) = (hunks(&b, &t), hunks(&b, &m));
    let (mut out, mut kept_both) = (Vec::new(), false);
    let (mut at, mut i, mut j) = (0, 0, 0);
    while i < ht.len() || j < hm.len() {
        // The next piece: a change, with every change of the other side that meets it.
        let (i0, j0) = (i, j);
        let first = |h: &Hunk| (h.0.start, h.0.end);
        let mut span = if j == hm.len() || i < ht.len() && first(&ht[i]) <= first(&hm[j]) {
            i += 1;
            ht[i - 1].0.clone()
        } else {
            j += 1;
            hm[j - 1].0.clone()
        };
        loop {
            if i < ht.len() && meet(&span, &ht[i].0) {
                span.end = span.end.max(ht[i].0.end);
                i += 1;
            } else if j < hm.len() && meet(&span, &hm[j].0) {
                span.end = span.end.max(hm[j].0.end);
                j += 1;
            } else {
                break;
            }
        }
        out.extend_from_slice(&b[at..span.start]);
        at = span.end;
        let (from_t, from_m) = (edited(&b, &t, &ht[i0..i], &span), edited(&b, &m, &hm[j0..j], &span));
        if j == j0 || holds(&from_t, &from_m) {
            out.extend(from_t);
        } else if i == i0 || holds(&from_m, &from_t) {
            out.extend(from_m);
        } else {
            kept_both = true;
            let same = from_t.iter().zip(&from_m).take_while(|(x, y)| x == y).count();
            out.extend(from_t);
            out.extend_from_slice(&from_m[same..]);
        }
    }
    out.extend_from_slice(&b[at..]);
    Merged { text: out.join("\n"), kept_both }
}

/// Whether two runs of base lines share a line, or are insertions at the same place. A line added
/// next to a changed one is a change of its own.
fn meet(a: &Range<usize>, b: &Range<usize>) -> bool {
    a == b || a.start < b.end && b.start < a.end
}

/// Whether `part`'s lines stand together in `all`.
fn holds(all: &[&str], part: &[&str]) -> bool {
    part.is_empty() || all.windows(part.len()).any(|w| w == part)
}

/// The base lines of `span` as one side has them.
fn edited<'a>(base: &[&'a str], side: &[&'a str], hunks: &[Hunk], span: &Range<usize>) -> Vec<&'a str> {
    let (mut out, mut at) = (Vec::new(), span.start);
    for (from, to) in hunks {
        out.extend_from_slice(&base[at..from.start]);
        out.extend_from_slice(&side[to.clone()]);
        at = from.end;
    }
    out.extend_from_slice(&base[at..span.end]);
    out
}

/// What changed from `a` to `b`, in order.
fn hunks(a: &[&str], b: &[&str]) -> Vec<Hunk> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    if x.is_empty() && y.is_empty() {
        return Vec::new();
    }
    if x.len().saturating_mul(y.len()) > MOST_PAIRS {
        return vec![(head..a.len() - tail, head..b.len() - tail)];
    }
    // The longest run of lines in common, from each pair of places on.
    let w = y.len() + 1;
    let mut common = vec![0u32; (x.len() + 1) * w];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            common[i * w + j] = if x[i] == y[j] { common[(i + 1) * w + j + 1] + 1 } else { common[(i + 1) * w + j].max(common[i * w + j + 1]) };
        }
    }
    let (mut out, mut i, mut j) = (Vec::new(), 0, 0);
    while i < x.len() || j < y.len() {
        let (i0, j0) = (i, j);
        while (i < x.len() || j < y.len()) && !(i < x.len() && j < y.len() && x[i] == y[j]) {
            if j == y.len() || i < x.len() && common[(i + 1) * w + j] >= common[i * w + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
        if (i, j) != (i0, j0) {
            out.push((head + i0..head + i, head + j0..head + j));
        }
        while i < x.len() && j < y.len() && x[i] == y[j] {
            i += 1;
            j += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_of_different_lines_both_apply() {
        for (base, theirs, mine, want) in [
            ("a\nb\nc", "A\nb\nc", "a\nb\nC", "A\nb\nC"),
            ("a\nb", "a\nb\nfrom the Mac", "from the phone\na\nb", "from the phone\na\nb\nfrom the Mac"),
            ("a\nb\nc", "a\nc", "a\nb\nc\nd", "a\nc\nd"),
            ("a", "a\nmore", "A", "A\nmore"),
            ("", "", "new", "new"),
            ("a", "a", "", ""),
            ("a\n", "a\nb\n", "a\n", "a\nb\n"),
        ] {
            assert_eq!(merge(base, theirs, mine), Merged { text: want.into(), kept_both: false }, "{base:?} {theirs:?} {mine:?}");
        }
    }

    #[test]
    fn where_both_changed_the_same_lines_both_stay() {
        let both = |base, theirs, mine| {
            let m = merge(base, theirs, mine);
            assert!(m.kept_both, "{m:?}");
            m.text
        };
        assert_eq!(both("", "from the Mac", "from the phone"), "from the Mac\nfrom the phone");
        assert_eq!(both("a\nb\nc", "a\nB1\nc", "a\nB2\nc"), "a\nB1\nB2\nc");
        assert_eq!(both("a", "a\nsame\nx", "a\nsame\ny"), "a\nsame\nx\ny");
    }

    #[test]
    fn an_edit_beats_a_removal_and_nothing_comes_twice() {
        assert_eq!(merge("a\nb", "a", "a\nb, and more").text, "a\nb, and more");
        assert_eq!(merge("a\nb", "a\nb, and more", "a").text, "a\nb, and more");
        // The edit is in already.
        assert_eq!(merge("", "from the Mac\nmine", "mine"), Merged { text: "from the Mac\nmine".into(), kept_both: false });
        assert_eq!(merge("a", "a\nx\ny", "a\nx"), Merged { text: "a\nx\ny".into(), kept_both: false });
    }

    #[test]
    fn later_edits_of_a_series_follow_the_first() {
        // Three saves on the phone, none of which knew of the Mac's.
        let mut notes = "Mac".to_string();
        for (base, mine) in [("", "ph"), ("ph", "phone"), ("phone", "phone\nand on")] {
            notes = merge(base, &notes, mine).text;
        }
        assert_eq!(notes, "Mac\nphone\nand on");
    }

    #[test]
    fn whatever_the_edits_every_line_written_is_kept() {
        // Every pair of edits of a short text: a line either side added is in the result.
        let texts: Vec<String> = (0..256u32).map(|n| (0..4).map(|i| ["a", "b", "c", "x"][(n >> (2 * i) & 3) as usize]).collect::<Vec<_>>().join("\n")).collect();
        for theirs in &texts {
            for mine in texts.iter().step_by(3) {
                let m = merge("a\nb\nc", theirs, mine);
                let lines: Vec<&str> = m.text.split('\n').collect();
                assert!(!(theirs.contains('x') || mine.contains('x')) || lines.contains(&"x"), "{theirs:?} {mine:?} {m:?}");
                assert_eq!(merge("a\nb\nc", mine, "a\nb\nc").text, *mine);
            }
        }
    }

    #[test]
    fn a_huge_text_is_merged_too() {
        let long = |mark: &str| (0..5000).map(|i| format!("{mark}{i}")).collect::<Vec<_>>().join("\n");
        let m = merge(&long("a"), &long("b"), &long("c"));
        assert!(m.kept_both && m.text.contains("b4999") && m.text.contains("c4999"));
    }
}
