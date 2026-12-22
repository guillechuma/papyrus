//! Where a paper's code and data are: links to its code, and to the archives its accession
//! numbers (SRP001540, PRJNA…, GSE…) belong to.

use crate::model::Summary;

/// Accession prefixes, the fewest digits that follow, and the page for one (`{}` is the whole
/// accession).
const ARCHIVES: &[(&str, usize, &str)] = &[
    ("GSE", 2, "https://www.ncbi.nlm.nih.gov/geo/query/acc.cgi?acc={}"),
    ("GSM", 3, "https://www.ncbi.nlm.nih.gov/geo/query/acc.cgi?acc={}"),
    ("PRJNA", 3, "https://www.ncbi.nlm.nih.gov/bioproject/{}"),
    ("PRJEB", 3, "https://www.ncbi.nlm.nih.gov/bioproject/{}"),
    ("PRJDB", 3, "https://www.ncbi.nlm.nih.gov/bioproject/{}"),
    ("SAMN", 5, "https://www.ncbi.nlm.nih.gov/biosample/{}"),
    ("SAMEA", 5, "https://www.ncbi.nlm.nih.gov/biosample/{}"),
    ("SRP", 5, "https://www.ncbi.nlm.nih.gov/sra/?term={}"),
    ("SRR", 5, "https://www.ncbi.nlm.nih.gov/sra/?term={}"),
    ("SRX", 5, "https://www.ncbi.nlm.nih.gov/sra/?term={}"),
    ("SRS", 5, "https://www.ncbi.nlm.nih.gov/sra/?term={}"),
    ("ERP", 5, "https://www.ncbi.nlm.nih.gov/sra/?term={}"),
    ("ERR", 5, "https://www.ncbi.nlm.nih.gov/sra/?term={}"),
    ("ERX", 5, "https://www.ncbi.nlm.nih.gov/sra/?term={}"),
    ("DRP", 5, "https://www.ncbi.nlm.nih.gov/sra/?term={}"),
    ("DRR", 5, "https://www.ncbi.nlm.nih.gov/sra/?term={}"),
    ("phs", 6, "https://www.ncbi.nlm.nih.gov/projects/gap/cgi-bin/study.cgi?study_id={}"),
    ("NC_", 6, "https://www.ncbi.nlm.nih.gov/nuccore/{}"),
    ("GCF_", 9, "https://www.ncbi.nlm.nih.gov/datasets/genome/{}"),
    ("GCA_", 9, "https://www.ncbi.nlm.nih.gov/datasets/genome/{}"),
    ("E-MTAB-", 1, "https://www.ebi.ac.uk/biostudies/arrayexpress/studies/{}"),
    ("E-GEOD-", 1, "https://www.ebi.ac.uk/biostudies/arrayexpress/studies/{}"),
    ("EGAS", 8, "https://ega-archive.org/studies/{}"),
    ("EGAD", 8, "https://ega-archive.org/datasets/{}"),
    ("PXD", 6, "https://www.ebi.ac.uk/pride/archive/projects/{}"),
    ("MTBLS", 1, "https://www.ebi.ac.uk/metabolights/{}"),
    ("EMD-", 4, "https://www.ebi.ac.uk/emdb/{}"),
    ("PRJCA", 6, "https://ngdc.cncb.ac.cn/bioproject/browse/{}"),
    ("CRA", 6, "https://ngdc.cncb.ac.cn/gsa/browse/{}"),
    ("HRA", 6, "https://ngdc.cncb.ac.cn/gsa-human/browse/{}"),
];

/// Sites that hold code, and what to call them.
const CODE_HOSTS: &[(&str, &str)] = &[
    ("github.com/", "GitHub"),
    ("gitlab.com/", "GitLab"),
    ("bitbucket.org/", "Bitbucket"),
    ("codeberg.org/", "Codeberg"),
    ("bioconductor.org/packages/", "Bioconductor"),
    ("cran.r-project.org/", "CRAN"),
    ("pypi.org/project/", "PyPI"),
];

/// The accession or DOI at the start of `s`: its length and its page.
fn accession(s: &str) -> Option<(usize, String)> {
    let b = s.as_bytes();
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    if s.starts_with("10.") {
        let n = digits(3);
        if n < 4 || b.get(3 + n) != Some(&b'/') {
            return None;
        }
        let end = s.find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | ',' | ';' | '|' | '"' | '<' | '>' | '*' | '`')).unwrap_or(s.len());
        let doi = s[..end].trim_end_matches(['.', ':']);
        return (doi.len() > 4 + n).then(|| (doi.len(), format!("https://doi.org/{doi}")));
    }
    let (prefix, _, page) = ARCHIVES.iter().find(|(p, least, _)| s.starts_with(p) && digits(p.len()) >= *least)?;
    let mut end = prefix.len() + digits(prefix.len());
    // Sequences carry a version: NC_000913.3.
    if prefix.ends_with('_') && b.get(end) == Some(&b'.') && digits(end + 1) > 0 {
        end += 1 + digits(end + 1);
    }
    if b.get(end).is_some_and(u8::is_ascii_alphanumeric) {
        return None;
    }
    Some((end, page.replace("{}", &s[..end])))
}

/// Rewrite each accession in `text` with `f(accession, page)`, leaving web addresses and
/// Markdown links alone.
fn map(text: &str, f: impl Fn(&str, &str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_inclusive(char::is_whitespace) {
        if word.contains("://") || word.contains("](") || word.contains("www.") || word.contains("doi.org/") {
            out.push_str(word);
            continue;
        }
        let mut i = 0;
        let mut before = ' ';
        while let Some(c) = word[i..].chars().next() {
            let hit = if before.is_alphanumeric() || matches!(before, '_' | '-' | '.' | '/') && c.is_ascii_digit() { None } else { accession(&word[i..]) };
            match hit {
                Some((n, page)) => {
                    out.push_str(&f(&word[i..i + n], &page));
                    before = '0';
                    i += n;
                }
                None => {
                    out.push(c);
                    before = c;
                    i += c.len_utf8();
                }
            }
        }
    }
    out
}

/// Markdown with its accession numbers and DOIs as links to their pages, and long web addresses
/// shown short: one can be wider than a phone.
pub fn link(md: &str) -> String {
    map(md, |id, page| format!("[{id}]({page})")).split_inclusive(char::is_whitespace).map(shorten).collect()
}

/// The longest address shown whole.
const LONGEST: usize = 36;

/// A word that is a long web address, as a link reading "bioconductor.org/…/DESeq2.html".
fn shorten(word: &str) -> String {
    let Some(at) = word.find("http://").or_else(|| word.find("https://")).filter(|_| !word.contains("](") && !word.contains('<')) else { return word.to_string() };
    let short = bare(&word[at..]);
    let end = at + word[at..].find(short).unwrap_or(0) + short.len();
    let (Some((host, _)), Some((_, last))) = (short.split_once('/'), short.rsplit_once('/')) else { return word.to_string() };
    if short.chars().count() <= LONGEST {
        return word.to_string();
    }
    let last: String = if last.chars().count() > LONGEST - 10 { last.chars().take(LONGEST - 11).chain(['…']).collect() } else { last.to_string() };
    format!("{}[{host}/…/{last}]({}){}", &word[..at], &word[at..end], &word[end..])
}

/// An address without what varies between writings of it.
fn bare(url: &str) -> &str {
    let u = url.trim();
    let u = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")).unwrap_or(u);
    let u = u.strip_prefix("www.").unwrap_or(u);
    let u = u.trim_end_matches(['.', ',', ';', ':', ')', ']', '>', '/', '"', '\'', '*', '`']);
    u.strip_suffix(".git").unwrap_or(u)
}

/// Text as it compares: a PDF breaks addresses over lines, and its Markdown escapes some signs.
fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace() && !matches!(c, '\\' | '-')).flat_map(char::to_lowercase).collect()
}

/// Keep to what the paper says: drop code links that are not in its text, and say so of
/// accession numbers that are not.
pub fn check_summary(s: &mut Summary, text: &str) {
    let text = squeezed(text);
    if let Some(code) = &mut s.code {
        code.retain(|url| {
            let u = squeezed(bare(url));
            u.contains('.') && u.contains('/') && text.contains(&u)
        });
    }
    let mark = |t: &str| map(t, |id, _| if text.contains(&squeezed(id)) { id.to_string() } else { format!("{id} (not found in the paper's text)") });
    s.methods.data_code_availability = mark(&s.methods.data_code_availability);
    for d in &mut s.methods.datasets {
        *d = mark(d);
    }
}

/// A place the paper's code is at.
#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    /// "tensorflow/tensor2tensor on GitHub".
    pub label: String,
    pub url: String,
}

impl Code {
    fn new(url: &str) -> Code {
        let bare = bare(url);
        let secure = url.trim().starts_with("https://") || CODE_HOSTS.iter().any(|(h, _)| bare.starts_with(h));
        let label = match CODE_HOSTS.iter().find(|(h, _)| bare.starts_with(h)) {
            Some((host, name)) => {
                let path: Vec<&str> = bare[host.len()..].split(['/', '?', '#', '=']).filter(|p| !p.is_empty()).collect();
                let what = match *name {
                    // One page a package, however it is reached.
                    "Bioconductor" | "CRAN" | "PyPI" => path.iter().rev().map(|p| p.trim_end_matches(".html")).find(|p| *p != "index").unwrap_or_default().to_string(),
                    _ => path.iter().take(2).copied().collect::<Vec<_>>().join("/"),
                };
                format!("{what} on {name}")
            }
            None => bare.to_string(),
        };
        Code { label, url: format!("{}://{}", if secure { "https" } else { "http" }, url.trim().split_once("://").map_or(bare, |(_, u)| bare_end(u))) }
    }
}

/// The address with its `www.`, less the punctuation around it.
fn bare_end(u: &str) -> &str {
    &u[..u.find(bare(u)).unwrap_or(0) + bare(u).len()]
}

/// The paper's own code. Readings from before it was asked for name it in what they say on
/// availability.
pub fn code(s: &Summary) -> Vec<Code> {
    let found: Vec<Code> = match &s.code {
        Some(urls) => urls.iter().map(|u| Code::new(u)).collect(),
        None => s
            .methods
            .data_code_availability
            .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '<' | '>'))
            .filter(|w| CODE_HOSTS.iter().any(|(h, _)| bare(w).strip_prefix(h).is_some_and(|path| !path.is_empty())))
            .map(Code::new)
            .collect(),
    };
    let mut out: Vec<Code> = Vec::new();
    for c in found {
        if !out.iter().any(|o| o.label.eq_ignore_ascii_case(&c.label)) {
            out.push(c);
        }
    }
    out.truncate(3);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accessions_become_links() {
        assert_eq!(
            link("Raw data: SRA:SRP004777, GSE1234 and E-MTAB-567."),
            "Raw data: SRA:[SRP004777](https://www.ncbi.nlm.nih.gov/sra/?term=SRP004777), [GSE1234](https://www.ncbi.nlm.nih.gov/geo/query/acc.cgi?acc=GSE1234) and [E-MTAB-567](https://www.ebi.ac.uk/biostudies/arrayexpress/studies/E-MTAB-567)."
        );
        assert_eq!(link("NC_000913.3; (doi:10.5281/zenodo.123)."), "[NC_000913.3](https://www.ncbi.nlm.nih.gov/nuccore/NC_000913.3); (doi:[10.5281/zenodo.123](https://doi.org/10.5281/zenodo.123)).");
        assert_eq!(link("SRR1039508–SRR1039523").matches("](").count(), 2);
        for same in ["https://x.org/SRP004777", "[SRP004777](https://x.org)", "GSE", "MYSRP004777", "SRP004777x", "version 10.2", "CRA 12", "C57BL/6J, 10 vs 11 – naïve"] {
            assert_eq!(link(same), same);
        }
    }

    #[test]
    fn long_addresses_are_shown_short() {
        assert_eq!(
            link("(http://www.bioconductor.org/packages/release/bioc/html/DESeq2.html). Next"),
            "([bioconductor.org/…/DESeq2.html](http://www.bioconductor.org/packages/release/bioc/html/DESeq2.html)). Next"
        );
        for same in ["see https://github.com/lh3/bwa.", "https://example.org/", "[x](https://example.org/a/very/long/way/down/to/the/end)", "none"] {
            assert_eq!(link(same), same);
        }
    }

    #[test]
    fn code_is_the_papers_own_and_in_its_text() {
        let mut s = Summary { code: Some(vec!["https://github.com/tensorflow/tensor2tensor".into(), "https://github.com/made/up".into()]), ..Summary::default() };
        s.methods.datasets = vec!["Mouse (SRP004777)".into(), "Rat (SRP999999)".into()];
        check_summary(&mut s, "available at [`https://github.com/ tensorflow/tensor2-\ntensor`]. Data: SRP00\n4777");
        assert_eq!(code(&s), vec![Code { label: "tensorflow/tensor2tensor on GitHub".into(), url: "https://github.com/tensorflow/tensor2tensor".into() }]);
        assert_eq!(s.methods.datasets, ["Mouse (SRP004777)", "Rat (SRP999999 (not found in the paper's text))"]);
    }

    #[test]
    fn earlier_readings_name_their_code_in_words() {
        let mut s = Summary::default();
        s.methods.data_code_availability = "Code: http://github.com/lh3/bwa. On Bioconductor (http://www.bioconductor.org/packages/release/bioc/html/DESeq2.html), and see https://github.com/ or https://github.com/lh3/bwa.git [p. 2].".into();
        let got = code(&s);
        assert_eq!(got.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["lh3/bwa on GitHub", "DESeq2 on Bioconductor"]);
        assert_eq!(got[0].url, "https://github.com/lh3/bwa");
        assert_eq!(got[1].url, "https://www.bioconductor.org/packages/release/bioc/html/DESeq2.html");
        s.code = Some(vec![]);
        assert!(code(&s).is_empty(), "the reader found none");
    }
}
