//! Source buffers, paragraph segmentation with stable ids, and revision bookkeeping.

use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;

/// Monotonic per-session revision counter (bumped by every edit on any file).
pub type Revision = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ParaId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpanKind {
    Preamble,
    Body,
    Env,
    Heading,
    /// After `\end{document}`
    Trailer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Span {
    pub id: ParaId,
    pub range: Range<usize>,
    pub kind: SpanKind,
    pub hash: u64,
    /// Revision of the last edit that touched this span.
    pub last_revision: Revision,
}

#[derive(Debug, Clone)]
pub struct Edit {
    pub start_byte: usize,
    pub end_byte: usize,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct FileBuf {
    /// Other TeX spellings of this file verified by the filesystem.
    pub(crate) aliases: Vec<String>,
    pub text: String,
    pub line_starts: Vec<usize>,
    pub spans: Vec<Span>,
    /// Extra block environments (theorem-like) that end a span like the built-in ones.
    pub extra_block_envs: Vec<String>,
    /// Heading names the capture has observed sharing their first paragraph.
    pub run_in_headings: Vec<String>,
    /// The last full segmentation found a `\begin` the file never closes and segmented as if
    /// it opened nothing: a window cannot tell whether an `\end` typed later closes it, so
    /// edits re-segment the whole file until it is closed.
    unclosed_begin: bool,
}

/// Resolve case only when the filesystem confirms it. Never fold two distinct files
/// on a case-sensitive volume, or redirect a symlink to a different relative path.
pub(crate) fn disk_key(root: &std::path::Path, rel: &str) -> String {
    if let Ok(path) = crate::paths::canonical(&root.join(rel)) {
        if let Ok(relative) = path.strip_prefix(root) {
            let name = crate::paths::tex(relative);
            if name == rel || name.to_lowercase() == rel.to_lowercase() {
                return name;
            }
        }
    }
    rel.to_string()
}

/// Block environments after whose `\end` a span ends (the capture closes the unit there); the
/// session adds theorem-like environments from the preamble through `FileBuf::extra_block_envs`.
pub use crate::piccache::PICTURE_ENVS;

pub const BLOCK_ENVS: &[&str] = &[
    "itemize",
    "enumerate",
    "description",
    "quote",
    "quotation",
    "verse",
    "center",
    "flushleft",
    "flushright",
    "abstract",
    "figure",
    "figure*",
    "table",
    "table*",
    "tabbing",
    // amsthm, verbatim material, setspace
    "proof",
    "verbatim",
    "verbatim*",
    "lstlisting",
    "Verbatim",
    "alltt",
    "spacing",
    // manual bibliography: its \section* heading and \bibitem list are one unit
    "thebibliography",
    // IEEEtran's index terms and its description list (nomenclature)
    "IEEEkeywords",
    "IEEEdescription",
    // pictures: a top-level picture is a unit of its own (blank lines inside it never split it)
    "tikzpicture",
    "circuitikz",
    "pgfpicture",
];
const HEADING_CMDS: &[&str] = &[
    "\\chapter",
    "\\section",
    "\\subsection",
    "\\subsubsection",
    "\\part",
    "\\paragraph",
    "\\subparagraph",
    "\\tableofcontents",
];

/// End of a standard heading's title and trailing labels, without expanding TeX.
pub(crate) fn heading_title_end(text: &str) -> Option<usize> {
    let b = text.as_bytes();
    let skip = |mut i: usize| {
        while i < b.len() {
            if b[i].is_ascii_whitespace() {
                i += 1;
            } else if b[i] == b'%' {
                i += text[i..].find('\n').unwrap_or(b.len() - i);
            } else {
                break;
            }
        }
        i
    };
    let group_end = |from: usize, close: u8| {
        let mut depth = if close == b'}' { 1 } else { 0 };
        let mut i = from + 1;
        while i < b.len() {
            match b[i] {
                b'\\' => i += 1,
                b'%' => i += text[i..].find('\n').unwrap_or(b.len() - i),
                b'{' => depth += 1,
                b'}' => {
                    if depth == 0 { return None; }
                    depth -= 1;
                    if close == b'}' && depth == 0 { return Some(i + 1); }
                }
                b']' if close == b']' && depth == 0 => return Some(i + 1),
                _ => {}
            }
            i += 1;
        }
        None
    };
    let start = skip(0);
    let command = HEADING_CMDS.iter().find(|h| {
        text[start..].starts_with(**h)
            && !text[start + h.len()..].starts_with(|c: char| c.is_ascii_alphabetic())
    })?;
    let mut i = skip(start + command.len());
    if *command == "\\tableofcontents" { return Some(i); }
    if b.get(i) == Some(&b'*') { i = skip(i + 1); }
    if b.get(i) == Some(&b'[') { i = skip(group_end(i, b']')?); }
    let mut end = if b.get(i) == Some(&b'{') {
        group_end(i, b'}')?
    } else if b.get(i) == Some(&b'\\') {
        let letters = text[i + 1..].bytes().take_while(u8::is_ascii_alphabetic).count();
        i + 1 + letters.max(text[i + 1..].chars().next()?.len_utf8())
    } else {
        i + text[i..].chars().next()?.len_utf8()
    };
    loop {
        i = skip(end);
        let Some(tail) = text[i..].strip_prefix("\\label") else { break };
        if tail.starts_with(|c: char| c.is_ascii_alphabetic()) { break; }
        i = skip(i + "\\label".len());
        if b.get(i) != Some(&b'{') { break; }
        end = group_end(i, b'}')?;
    }
    Some(end)
}

pub fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// `\input{…}`, `\include[*]{…}` and `\subfile{…}` commands in `text` (outside comments), as
/// (byte range of the command, project-relative target with a `.tex` extension). Absolute
/// paths, `..`, and names built from macros are skipped.
pub(crate) fn find_inputs(text: &str) -> Vec<(Range<usize>, String, &'static str)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                i += text[i..].find('\n').map(|k| k + 1).unwrap_or(b.len() - i);
            }
            b'\\' => {
                let start = i;
                i += 1;
                let name_end = i + text[i..]
                    .bytes()
                    .take_while(|c| c.is_ascii_alphabetic())
                    .count();
                if name_end == i {
                    // escaped character (\%, \\ …): skip it so the next byte is not a comment start
                    i = (i + 1).min(b.len());
                    continue;
                }
                let name = &text[i..name_end];
                i = name_end;
                if !matches!(name, "input" | "include" | "subfile") {
                    continue;
                }
                let mut j = name_end;
                while j < b.len() && b[j] == b' ' {
                    j += 1;
                }
                if name == "include" && b.get(j) == Some(&b'*') {
                    j += 1;
                    while j < b.len() && b[j] == b' ' {
                        j += 1;
                    }
                }
                let (arg, end) = if j < b.len() && b[j] == b'{' {
                    let Some(close) = text[j..].find('}') else {
                        break;
                    };
                    (&text[j + 1..j + close], j + close + 1)
                } else if name == "input" && j < b.len() {
                    // plain TeX form: \input file
                    let k = j + text[j..]
                        .bytes()
                        .take_while(|c| {
                            !c.is_ascii_whitespace() && *c != b'\\' && *c != b'{' && *c != b'}'
                        })
                        .count();
                    (&text[j..k], k)
                } else {
                    continue;
                };
                i = end.max(i);
                if let Some(t) = normalize_input_target(arg) {
                    let kind = match name {
                        "input" => "input",
                        "include" => "include",
                        _ => "subfile",
                    };
                    out.push((start..end, t, kind));
                }
            }
            _ => i += 1,
        }
    }
    out
}

fn normalize_input_target(arg: &str) -> Option<String> {
    let t = arg.trim().trim_matches('"');
    let t = t.strip_prefix("./").unwrap_or(t);
    if t.is_empty()
        || t.starts_with('/')
        || t.contains("..")
        || t.contains('\\')
        || t.contains('#')
        || t.contains(',')
    {
        return None;
    }
    let last = t.rsplit('/').next().unwrap_or(t);
    Some(if last.contains('.') {
        t.to_string()
    } else {
        format!("{t}.tex")
    })
}

/// Files `text` pulls in with `\input`/`\include`/`\subfile`, normalised to project-relative
/// paths with a `.tex` extension, in order of appearance.
pub fn input_targets(text: &str) -> Vec<String> {
    find_inputs(text).into_iter().map(|(_, t, _)| t).collect()
}

/// Files read with `\input` (not `\include`) by any of `texts`: LaTeX reads the rest of the
/// `\input` line after the file, so a paragraph that ends at such a file's end keeps one
/// interword space before `\parfillskip` (see `fast_source`).
pub fn inputted_files(
    texts: &std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeSet<String> {
    texts
        .values()
        .flat_map(|t| find_inputs(t))
        .filter(|(_, _, kind)| *kind == "input" || *kind == "subfile")
        .map(|(_, t, _)| t)
        .collect()
}

/// The source the fast path typesets for a span: its text without the trailing newline, plus
/// `\n{}` when the span ends a file read with `\input` without a final blank line. At that
/// point TeX produces a second end-of-line space (the parent's `\input` line), and `\par`
/// removes only the last glue, so the paragraph keeps one trailing space; `{}` on a new line
/// reproduces that space token exactly (same space factor), and nothing else. A span that ends
/// with a block environment (a float, a list, a theorem) gets no `{}`: TeX is in vertical mode
/// there and drops the space, and the unit must end with the environment's `\end` to be
/// classified as that environment (`eligibility::unit_shape`).
pub fn fast_source(fb: &FileBuf, span: &Span, file_is_inputted: bool) -> String {
    let text = fb.text[span.range.clone()].trim_end_matches('\n');
    let mut src = text.to_string();
    if file_is_inputted && span.kind != SpanKind::Trailer && !text.trim().is_empty() {
        let rest = &fb.text[span.range.end..];
        let own = &fb.text[span.range.clone()];
        let own_tail = &own[own.trim_end().len()..];
        let ends_file = rest.trim().is_empty()
            && own_tail.matches('\n').count() + rest.matches('\n').count() <= 1;
        if ends_file && !ends_with_block_env(fb, text) {
            src.push_str("\n{}");
        }
    }
    src
}

/// The last non-comment line of `text` ends with `\end{…}` of a block environment.
fn ends_with_block_env(fb: &FileBuf, text: &str) -> bool {
    text.lines()
        .map(|l| strip_comment(l).trim())
        .rfind(|l| !l.is_empty())
        .and_then(|l| l.strip_suffix('}')?.rsplit_once("\\end{"))
        .is_some_and(|(_, name)| {
            BLOCK_ENVS.contains(&name) || fb.extra_block_envs.iter().any(|e| e == name)
        })
}

/// `main` plus, transitively, every file it inputs that exists under `root` (missing files are
/// left to the compiler to report), keyed by project-relative path.
pub fn load_project_files(
    root: &std::path::Path,
    main: &str,
) -> anyhow::Result<std::collections::BTreeMap<String, String>> {
    use anyhow::Context;
    let mut files = std::collections::BTreeMap::new();
    let main_text =
        std::fs::read_to_string(root.join(main)).with_context(|| format!("reading {main}"))?;
    let mut queue = input_targets(&main_text);
    files.insert(main.to_string(), main_text);
    while let Some(rel) = queue.pop() {
        if files.contains_key(&rel) || files.len() > 256 {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&rel)) else {
            continue;
        };
        queue.extend(input_targets(&text));
        files.insert(rel, text);
    }
    Ok(files)
}

/// Files reachable from `text` through `\input`/`\include` chains, restricted to `files`.
pub fn transitive_inputs(
    text: &str,
    files: &std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeSet<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut queue = input_targets(text);
    while let Some(rel) = queue.pop() {
        if !files.contains_key(&rel) || !seen.insert(rel.clone()) {
            continue;
        }
        queue.extend(input_targets(&files[&rel]));
    }
    seen
}

/// `text` with every `\input{f}`/`\include{f}` whose target is in `files` replaced by that
/// file's text (recursively, bounded depth): the preamble the fast server loads, so it sees the
/// host's buffers of preamble files rather than what is on disk.
pub fn expand_inputs(text: &str, files: &std::collections::BTreeMap<String, String>) -> String {
    fn go(text: &str, files: &std::collections::BTreeMap<String, String>, depth: u32) -> String {
        if depth > 8 {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for (range, target, _) in find_inputs(text) {
            if let Some(t) = files.get(&target) {
                out.push_str(&text[last..range.start]);
                out.push_str(&go(t, files, depth + 1));
                out.push('\n');
                last = range.end;
            }
        }
        out.push_str(&text[last..]);
        out
    }
    go(text, files, 0)
}

/// Setup statements found in the document body (see `eligibility::setup_statements`), in
/// document order: the main file's body, then the files the body reads. A file read only in
/// the preamble is not scanned: `crate::server_preamble` inlines it there already. Chunks are
/// separated by blank lines, like the segmenter's paragraph spans.
pub fn body_setup_statements(
    texts: &std::collections::BTreeMap<String, String>,
    main: &str,
) -> Vec<String> {
    // segmented like the session does it, so a definition inside an environment (a
    // \newcommand in a tikzpicture, between blank lines) is part of that environment's span
    // and never a setup statement of its own
    let mut out = Vec::new();
    let mut ids = IdAllocator(0);
    let mut scan = |text: &str| {
        let fb = FileBuf::new(text, &mut ids, 1);
        for sp in &fb.spans {
            if sp.kind != SpanKind::Body {
                continue;
            }
            let stripped = crate::eligibility::strip_comments(&fb.text[sp.range.clone()]);
            if let Some(st) = crate::eligibility::setup_statements(&stripped) {
                out.push(st);
            }
        }
    };
    if let Some(t) = texts.get(main) {
        scan(t);
        // a file read in both the preamble and the body is read again by the body
        let body = crate::split_preamble(t).map_or(t.as_str(), |(_, body)| body);
        for name in transitive_inputs(body, texts) {
            if name != main {
                scan(&texts[&name]);
            }
        }
    }
    out
}

/// The file buffers of a project (offline tools): spans are found across files by id.
#[derive(Default)]
pub struct FileSet {
    pub files: std::collections::BTreeMap<String, FileBuf>,
    /// Files read with `\input` (see `fast_source`).
    pub inputted: std::collections::BTreeSet<String>,
}

impl FileSet {
    pub fn span_text(&self, id: ParaId) -> Option<&str> {
        self.files.values().find_map(|fb| fb.span_text(id))
    }
    /// What the fast path compiles for span `id` (see `fast_source`).
    pub fn fast_source(&self, id: ParaId) -> Option<String> {
        self.files.iter().find_map(|(name, fb)| {
            fb.span(id)
                .map(|sp| fast_source(fb, sp, self.inputted.contains(name)))
        })
    }
    pub fn get(&self, rel: &str) -> Option<&FileBuf> {
        self.files.get(rel)
    }
}

fn compute_line_starts(text: &str) -> Vec<usize> {
    let mut v = vec![0];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            v.push(i + 1);
        }
    }
    v
}

/// Boundaries of paragraph-ish units in `text`, as byte ranges with kinds (ids not assigned).
#[cfg(test)]
fn segment(text: &str, extra_block_envs: &[String]) -> Vec<(Range<usize>, SpanKind)> {
    segment_lenient(text, extra_block_envs, &[]).0
}

/// `segment`, and whether a `\begin` the file never closes was segmented as opening nothing.
fn segment_lenient(text: &str, extra_block_envs: &[String], run_in_headings: &[String]) -> (Vec<(Range<usize>, SpanKind)>, bool) {
    let mut out: Vec<(Range<usize>, SpanKind)> = Vec::new();
    let begin_doc = find_command(text, "\\begin{document}");
    let end_doc = find_command(text, "\\end{document}");
    let body_start = match begin_doc {
        Some(i) => {
            let e = i + "\\begin{document}".len();
            // preamble includes the \begin{document} line
            let e = text[e..]
                .find('\n')
                .map(|k| e + k + 1)
                .unwrap_or(text.len());
            out.push((0..e, SpanKind::Preamble));
            e
        }
        None => 0,
    };
    let body_end = end_doc.filter(|e| *e >= body_start).unwrap_or(text.len());
    let prefix = out.len();
    // A `\begin` the file never closes (one being typed, `\begin{equation}` before its
    // `\end`): segmenting as if it opened nothing keeps every unit after it as it was, instead
    // of one unit swallowing the rest of the file; the unit holding it is refused as unfinished
    // by the eligibility scan until the `\end` is typed. Skipping one can change what the
    // appendix rule sees, so repeat until nothing more is left open (a few rounds at most).
    let mut skip: Vec<(usize, usize)> = Vec::new();
    for _ in 0..8 {
        out.truncate(prefix);
        let unclosed =
            segment_body_skipping(text, body_start, body_end, &mut out, extra_block_envs, run_in_headings, &skip);
        if unclosed.is_empty() {
            break;
        }
        skip.extend(unclosed);
    }
    if body_end < text.len() {
        out.push((body_end..text.len(), SpanKind::Trailer));
    }
    (out, !skip.is_empty())
}

/// Segment `text[body_start..body_end]` (body material only) appending absolute ranges to `out`.
/// Returns false when the slice ends inside an unclosed environment (the caller must then
/// re-segment the whole file: the environment may close after the slice).
fn segment_body(
    text: &str,
    body_start: usize,
    body_end: usize,
    out: &mut Vec<(Range<usize>, SpanKind)>,
    extra_block_envs: &[String],
    run_in_headings: &[String],
) -> bool {
    segment_body_skipping(text, body_start, body_end, out, extra_block_envs, run_in_headings, &[]).is_empty()
}

/// `segment_body` that treats the `\begin`s in `skip` (line index in the slice, index among the
/// line's `\begin`s) as opening nothing. Returns the `\begin`s still open at the end.
fn segment_body_skipping(
    text: &str,
    body_start: usize,
    body_end: usize,
    out: &mut Vec<(Range<usize>, SpanKind)>,
    extra_block_envs: &[String],
    run_in_headings: &[String],
    skip: &[(usize, usize)],
) -> Vec<(usize, usize)> {
    let is_block =
        |name: &str| BLOCK_ENVS.contains(&name) || extra_block_envs.iter().any(|e| e == name);
    let body = &text[body_start..body_end];
    let lines: Vec<(usize, &str)> = {
        let mut v = Vec::new();
        let mut p = 0;
        for l in body.split_inclusive('\n') {
            v.push((p, l));
            p += l.len();
        }
        v
    };
    let flush = |out: &mut Vec<(Range<usize>, SpanKind)>, s: usize, e: usize, k: SpanKind| {
        if e > s && !body[s..e].trim().is_empty() {
            out.push((body_start + s..body_start + e, k));
        }
    };
    let mut cur_start: Option<usize> = None;
    let mut env_stack: Vec<String> = Vec::new();
    let mut env_inline: Vec<bool> = Vec::new(); // parallel to env_stack: an inline picture
    let mut env_origin: Vec<(usize, usize)> = Vec::new(); // parallel to env_stack: the `\begin`
    let mut cur_kind = SpanKind::Body;
    // the current span ends before the next non-blank line: after a heading's braces closed or
    // after a block environment closed (the capture closes the unit at those points)
    let mut split_pending = false;
    let mut heading_body = false;
    let mut waiting_run_in_body = false;
    for (li, (lstart, line)) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let stripped = strip_comment(trimmed);
        let is_blank = stripped.trim().is_empty() && !trimmed.starts_with('%');
        // The appendix environment changes section-numbering context; it is not a box
        // containing one capture unit. Keep its boundary commands as non-rendering spans
        // and segment the headings/proofs inside normally. Their captured contexts retain
        // the actual TeX group and numbering state; the source itself is never rewritten.
        if env_stack.is_empty()
            && matches!(stripped.trim(), "\\begin{appendix}" | "\\end{appendix}")
        {
            if let Some(s) = cur_start.take() {
                flush(out, s, *lstart, cur_kind);
            }
            flush(out, *lstart, *lstart + line.len(), SpanKind::Body);
            split_pending = false;
            heading_body = false;
            waiting_run_in_body = false;
            continue;
        }
        // environment tracking (only at line starts, which covers the common layout)
        let (begins, origins): (Vec<String>, Vec<(usize, usize)>) = if stripped.contains("\\begin{") {
            find_all_envs(stripped, "\\begin{")
                .into_iter()
                .enumerate()
                .filter(|(k, _)| !skip.contains(&(li, *k)))
                .map(|(k, b)| (b, (li, k)))
                .unzip()
        } else {
            (Vec::new(), Vec::new())
        };
        let ends: Vec<String> = if stripped.contains("\\end{") {
            find_all_envs(stripped, "\\end{")
        } else {
            Vec::new()
        };
        let heading = HEADING_CMDS.iter().any(|h| stripped.starts_with(h)
            && !stripped[h.len()..].starts_with(|c: char| c.is_ascii_alphabetic()));
        // a picture environment opened while a paragraph is open (text before it in this span
        // or on its line) is an inline box of that paragraph, as the capture sees it (no unit
        // of its own); the same rule as eligibility.rs (content_start before the \begin)
        let inline_picture = begins.iter().any(|b| PICTURE_ENVS.contains(&b.as_str())) && {
            let k = PICTURE_ENVS
                .iter()
                .filter_map(|e| stripped.find(&format!("\\begin{{{e}}}")))
                .min()
                .unwrap_or(0);
            let paragraph_open = env_stack.is_empty()
                && !split_pending
                && cur_kind == SpanKind::Body
                && cur_start.is_some();
            let mut before = String::new();
            if paragraph_open {
                before.push_str(&body[cur_start.unwrap()..*lstart]);
            }
            before.push_str(&stripped[..k]);
            crate::eligibility::has_content(&before)
        };
        if env_stack.is_empty() {
            if is_blank && trimmed.is_empty() && !waiting_run_in_body {
                if let Some(s) = cur_start.take() {
                    flush(out, s, *lstart, cur_kind);
                }
                split_pending = false;
                continue;
            }
            if cur_start.is_none() {
                cur_start = Some(*lstart);
                cur_kind = if heading {
                    SpanKind::Heading
                } else {
                    SpanKind::Body
                };
                heading_body = false;
                waiting_run_in_body = false;
                split_pending = false;
            } else if (heading && (cur_kind != SpanKind::Heading || heading_body || waiting_run_in_body)) || split_pending {
                // a heading command starts a new unit even without a blank line, and a unit ends
                // after a heading or a block environment
                flush(out, cur_start.unwrap(), *lstart, cur_kind);
                cur_start = Some(*lstart);
                cur_kind = if heading {
                    SpanKind::Heading
                } else {
                    SpanKind::Body
                };
                heading_body = false;
                waiting_run_in_body = false;
                split_pending = false;
            }
            if begins
                .iter()
                .any(|b| !(inline_picture && PICTURE_ENVS.contains(&b.as_str())))
            {
                cur_kind = SpanKind::Env;
                waiting_run_in_body = false;
            }
            if cur_kind == SpanKind::Heading && !heading_body && begins.is_empty() {
                let source = &body[cur_start.unwrap()..*lstart + line.len()];
                if let Some(end) = heading_title_end(source) {
                    heading_body = crate::eligibility::has_content(&source[end..]);
                    waiting_run_in_body = !heading_body && run_in_headings.iter().any(|name| {
                        source.trim_start().strip_prefix('\\').and_then(|s| s.strip_prefix(name))
                            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphabetic()))
                    });
                    split_pending = !heading_body && !waiting_run_in_body;
                }
            }
        }
        for (b, origin) in begins.into_iter().zip(origins) {
            let inline = inline_picture && PICTURE_ENVS.contains(&b.as_str());
            env_stack.push(b);
            env_inline.push(inline);
            env_origin.push(origin);
        }
        for e in ends {
            if let Some(idx) = env_stack.iter().rposition(|x| *x == e) {
                let inline = env_inline[idx];
                env_stack.truncate(idx);
                env_inline.truncate(idx);
                env_origin.truncate(idx);
                // A proof/list inside a local wrapper is still a completed capture unit.
                // Defer the split until every enclosing environment closes, rather than
                // losing its boundary and merging a following equation or proof into it.
                if is_block(&e) && !inline {
                    split_pending = true;
                }
            }
        }
    }
    if let Some(s) = cur_start {
        flush(out, s, body.len(), cur_kind);
    }
    env_origin
}

/// Strip an unescaped `%` comment from a source line.
pub fn strip_comment(line: &str) -> &str {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' {
            i += 2;
            continue;
        }
        if b[i] == b'%' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

/// Does TeX read the body of environment `name` verbatim (`verbatim`, `Verbatim`,
/// `lstlisting`, `minted`, `comment`, `luacode*`, `filecontents` …), so that a `\begin{document}`
/// or a `%` in it is text?
pub(crate) fn is_verbatim_env(name: &str) -> bool {
    let n = name.trim_end_matches('*').to_ascii_lowercase();
    n == "comment"
        || n == "alltt"
        || ["verbatim", "listing", "minted", "luacode", "filecontents"]
            .iter()
            .any(|p| n.contains(p))
}

/// `line` with the argument of every `\verb<c>…<c>` (and `\verb*`) blanked, delimiters
/// included, byte for byte (offsets are kept).
fn blank_verb(line: &str) -> String {
    let mut b = line.as_bytes().to_vec();
    let mut i = 0;
    while let Some(k) = line[i..].find("\\verb") {
        let mut j = i + k + "\\verb".len();
        if j < b.len() && b[j].is_ascii_alphabetic() {
            // a longer control word (\verbatim)
            i = j;
            continue;
        }
        if j < b.len() && b[j] == b'*' {
            j += 1;
        }
        let Some(delim) = line[j..].chars().next() else {
            break;
        };
        let body = j + delim.len_utf8();
        let end = line[body..]
            .find(delim)
            .map(|e| body + e + delim.len_utf8())
            .unwrap_or(line.len());
        for x in &mut b[j..end] {
            *x = b' ';
        }
        i = end;
    }
    // only whole characters were replaced by spaces
    String::from_utf8(b).unwrap_or_else(|_| line.to_string())
}

/// Byte offset of the first `marker` (`\begin{document}`, `\end{document}`) that TeX reads as
/// a command: not in a `%` comment, a `\verb` or the body of a verbatim-like environment (a
/// chapter that shows a whole document in `verbatim`, a `\verb|\end{document}|`).
pub(crate) fn find_command(text: &str, marker: &str) -> Option<usize> {
    // the first verbatim-like `\begin{env}` in `vis`: (offset, env, length of the \begin)
    fn verbatim_begin(vis: &str) -> Option<(usize, String, usize)> {
        let mut from = 0;
        while let Some(k) = vis[from..].find("\\begin{") {
            let at = from + k;
            let name_start = at + "\\begin{".len();
            let close = vis[name_start..].find('}')?;
            let env = &vis[name_start..name_start + close];
            if is_verbatim_env(env) {
                return Some((at, env.to_string(), name_start + close + 1 - at));
            }
            from = name_start;
        }
        None
    }
    let mut verb_env: Option<String> = None;
    let mut off = 0;
    for line in text.split_inclusive('\n') {
        let start = off;
        off += line.len();
        // a cursor over the raw line: outside verbatim bodies the line is read as TeX reads it
        // (no comments, no \verb arguments); inside one only its \end{env} counts
        let mut pos = 0;
        loop {
            if let Some(env) = verb_env.take() {
                let end = format!("\\end{{{env}}}");
                match line[pos..].find(&end) {
                    Some(k) => pos += k + end.len(),
                    None => {
                        verb_env = Some(env);
                        break;
                    }
                }
            }
            let visible = blank_verb(&line[pos..]);
            let visible = strip_comment(&visible);
            let m = visible.find(marker);
            match (m, verbatim_begin(visible)) {
                (Some(mk), Some((bk, _, _))) if mk < bk => return Some(start + pos + mk),
                (Some(mk), None) => return Some(start + pos + mk),
                (_, Some((bk, env, blen))) => {
                    pos += bk + blen;
                    verb_env = Some(env);
                }
                (None, None) => break,
            }
        }
    }
    None
}

fn find_all_envs(line: &str, prefix: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut idx = 0;
    while let Some(p) = line[idx..].find(prefix) {
        let s = idx + p + prefix.len();
        if let Some(e) = line[s..].find('}') {
            v.push(line[s..s + e].to_string());
            idx = s + e;
        } else {
            break;
        }
    }
    v
}

pub struct IdAllocator(pub u64);
impl IdAllocator {
    pub fn next_id(&mut self) -> ParaId {
        self.0 += 1;
        ParaId(self.0)
    }
}

/// Outcome of applying an edit to a file.
#[derive(Debug, Clone, Default, Serialize)]
pub struct EditOutcome {
    pub touched: Vec<ParaId>,
    pub added: Vec<ParaId>,
    pub removed: Vec<ParaId>,
    pub preamble_changed: bool,
}

impl FileBuf {
    pub(crate) fn remember_name(&mut self, key: &str, spelling: &str) {
        if spelling != key && !self.aliases.iter().any(|a| a == spelling) {
            self.aliases.push(spelling.to_owned());
        }
    }

    pub fn new(text: &str, ids: &mut IdAllocator, rev: Revision) -> FileBuf {
        Self::with_block_envs(text, ids, rev, Vec::new())
    }

    pub fn with_block_envs(
        text: &str,
        ids: &mut IdAllocator,
        rev: Revision,
        extra_block_envs: Vec<String>,
    ) -> FileBuf {
        let mut fb = FileBuf {
            aliases: Vec::new(),
            text: text.to_string(),
            line_starts: compute_line_starts(text),
            spans: Vec::new(),
            extra_block_envs,
            run_in_headings: Vec::new(),
            unclosed_begin: false,
        };
        fb.resegment(ids, rev);
        fb
    }

    /// Re-segment the whole buffer (new ids for every span).
    pub fn resegment(&mut self, ids: &mut IdAllocator, rev: Revision) {
        let (units, unclosed) = segment_lenient(&self.text, &self.extra_block_envs, &self.run_in_headings);
        self.unclosed_begin = unclosed;
        self.spans = units
            .into_iter()
            .map(|(range, kind)| {
                let hash = hash_str(&self.text[range.clone()]);
                Span {
                    id: ids.next_id(),
                    range,
                    kind,
                    hash,
                    last_revision: rev,
                }
            })
            .collect();
    }

    /// Learn capture facts without invalidating IDs or failure history of unchanged units.
    pub fn learn_run_in_headings(&mut self, names: &[String], ids: &mut IdAllocator, rev: Revision) -> bool {
        let mut merged = self.run_in_headings.clone();
        merged.extend_from_slice(names);
        merged.sort();
        merged.dedup();
        if merged == self.run_in_headings { return false; }
        let old: std::collections::BTreeMap<_, _> = self.spans.iter()
            .map(|sp| ((sp.range.start, sp.range.end), sp.clone())).collect();
        self.run_in_headings = merged;
        self.resegment(ids, rev);
        for span in &mut self.spans {
            if let Some(previous) = old.get(&(span.range.start, span.range.end)) {
                if previous.hash == span.hash && previous.kind == span.kind {
                    *span = previous.clone();
                }
            }
        }
        true
    }

    pub fn line_of(&self, byte: usize) -> usize {
        match self.line_starts.binary_search(&byte) {
            Ok(i) => i + 1,
            Err(i) => i,
        }
    }
    /// 1-based inclusive line range of a span.
    pub fn line_range(&self, span: &Span) -> (i64, i64) {
        let end = span.range.end.saturating_sub(1).max(span.range.start);
        (
            self.line_of(span.range.start) as i64,
            self.line_of(end) as i64,
        )
    }
    pub fn span_at(&self, byte: usize) -> Option<&Span> {
        self.spans
            .iter()
            .find(|s| s.range.start <= byte && byte <= s.range.end)
    }
    pub fn span(&self, id: ParaId) -> Option<&Span> {
        self.spans.iter().find(|s| s.id == id)
    }
    pub fn span_text(&self, id: ParaId) -> Option<&str> {
        self.span(id).map(|s| &self.text[s.range.clone()])
    }

    /// Apply a byte-range replacement, re-segment, and keep ids stable where the content did not
    /// change (before the edit by position, after it by content hash); the edited unit keeps its
    /// id when the edit maps one old unit to one new unit.
    pub fn apply(&mut self, edit: &Edit, ids: &mut IdAllocator, rev: Revision) -> EditOutcome {
        let start = edit.start_byte.min(self.text.len());
        let end = edit.end_byte.clamp(start, self.text.len());
        let old_spans = std::mem::take(&mut self.spans);
        let delta = edit.text.len() as i64 - (end - start) as i64;
        // in-place splice: one memmove of the tail instead of a full copy
        self.text.replace_range(start..end, &edit.text);
        // incremental line-start table: drop entries inside the replaced range, shift the rest,
        // insert the newlines of the inserted text
        let first_after = self.line_starts.partition_point(|&p| p <= start);
        let last_removed = self.line_starts.partition_point(|&p| p <= end);
        let mut inserted: Vec<usize> = edit
            .text
            .bytes()
            .enumerate()
            .filter(|(_, b)| *b == b'\n')
            .map(|(i, _)| start + i + 1)
            .collect();
        let tail: Vec<usize> = self.line_starts[last_removed..]
            .iter()
            .map(|&p| (p as i64 + delta) as usize)
            .collect();
        self.line_starts.truncate(first_after);
        self.line_starts.append(&mut inserted);
        self.line_starts.extend(tail);
        debug_assert_eq!(self.line_starts, compute_line_starts(&self.text));
        // Windowed re-segmentation: body spans are delimited by blank lines (environments are kept
        // whole), so re-segmenting from the start of the span before the edit to the end of the
        // span after it reproduces exactly what a full pass would produce there. Edits touching
        // the preamble, the trailer or no span at all fall back to a full pass.
        // spans touched by the edit, or (for an edit in a gap between spans) its neighbours
        let touches = |sp: &Span| sp.range.start <= end && start <= sp.range.end;
        let first_touched = old_spans
            .iter()
            .position(touches)
            .or_else(|| old_spans.iter().rposition(|sp| sp.range.end <= start));
        let last_touched = old_spans
            .iter()
            .rposition(touches)
            .or_else(|| old_spans.iter().position(|sp| sp.range.start >= end));
        // The window is bounded by the neighbouring spans; when a neighbour is the preamble or
        // the trailer the window starts (ends) at the body boundary instead, which is fixed.
        let window: Option<(usize, usize)> = match (first_touched, last_touched) {
            (Some(a), Some(b)) if a <= b && a > 0 && b + 1 < old_spans.len() => {
                let (lo, hi) = (a - 1, b + 1);
                let lo_ok = matches!(
                    old_spans[lo].kind,
                    SpanKind::Body | SpanKind::Heading | SpanKind::Env | SpanKind::Preamble
                );
                let hi_ok = matches!(
                    old_spans[hi].kind,
                    SpanKind::Body | SpanKind::Heading | SpanKind::Env | SpanKind::Trailer
                );
                let mid_ok = old_spans[a..=b].iter().all(|sp| {
                    matches!(sp.kind, SpanKind::Body | SpanKind::Heading | SpanKind::Env)
                });
                if lo_ok
                    && hi_ok
                    && mid_ok
                    && !edit.text.contains("\\begin{document}")
                    && !edit.text.contains("\\end{document}")
                {
                    Some((lo, hi))
                } else {
                    None
                }
            }
            _ => None,
        };
        let window = window.filter(|_| !self.unclosed_begin);
        let mut full = || {
            let (units, unclosed) = segment_lenient(&self.text, &self.extra_block_envs, &self.run_in_headings);
            self.unclosed_begin = unclosed;
            units
        };
        let new_units: Vec<(Range<usize>, SpanKind)> = if let Some((lo, hi)) = window {
            let lo_is_preamble = old_spans[lo].kind == SpanKind::Preamble;
            let hi_is_trailer = old_spans[hi].kind == SpanKind::Trailer;
            let win_start = if lo_is_preamble {
                old_spans[lo].range.end
            } else {
                old_spans[lo].range.start
            };
            let win_end = (if hi_is_trailer {
                old_spans[hi].range.start
            } else {
                old_spans[hi].range.end
            } as i64
                + delta) as usize;
            let keep_prefix = if lo_is_preamble { lo + 1 } else { lo };
            let mut units: Vec<(Range<usize>, SpanKind)> = old_spans[..keep_prefix]
                .iter()
                .map(|sp| (sp.range.clone(), sp.kind))
                .collect();
            if segment_body(
                &self.text,
                win_start,
                win_end,
                &mut units,
                &self.extra_block_envs,
                &self.run_in_headings,
            ) {
                let tail_from = if hi_is_trailer { hi } else { hi + 1 };
                for sp in &old_spans[tail_from..] {
                    units.push((
                        (sp.range.start as i64 + delta) as usize
                            ..(sp.range.end as i64 + delta) as usize,
                        sp.kind,
                    ));
                }
                units
            } else {
                full()
            }
        } else {
            full()
        };
        // old spans before the edit whose range came out unchanged are unchanged (a span that
        // merely borders the edit, like the preamble when typing at the top of the first
        // paragraph, is unchanged too when its range is)
        let mut prefix = 0;
        while prefix < old_spans.len()
            && prefix < new_units.len()
            && old_spans[prefix].range.end <= start
            && old_spans[prefix].range == new_units[prefix].0
        {
            prefix += 1;
        }
        // old spans entirely after the edit, matched from the end with the byte delta applied
        let mut suffix = 0;
        while suffix < old_spans.len() - prefix && suffix < new_units.len() - prefix {
            let o = &old_spans[old_spans.len() - 1 - suffix];
            let n = &new_units[new_units.len() - 1 - suffix];
            let shifted =
                (o.range.start as i64 + delta) as usize..(o.range.end as i64 + delta) as usize;
            if o.range.start >= end && n.0 == shifted {
                suffix += 1;
            } else {
                break;
            }
        }
        let mut outcome = EditOutcome::default();
        let mut spans = Vec::with_capacity(new_units.len());
        spans.extend(old_spans[..prefix].iter().cloned());
        let old_mid = &old_spans[prefix..old_spans.len() - suffix];
        let new_mid = &new_units[prefix..new_units.len() - suffix];
        if old_mid.len() == 1 && new_mid.len() == 1 {
            let o = &old_mid[0];
            let (range, kind) = new_mid[0].clone();
            let hash = hash_str(&self.text[range.clone()]);
            outcome.preamble_changed |= o.kind == SpanKind::Preamble || kind == SpanKind::Preamble;
            outcome.touched.push(o.id);
            spans.push(Span {
                id: o.id,
                range,
                kind,
                hash,
                last_revision: rev,
            });
        } else {
            // A boundary change (split, merge, a paragraph typed fresh). The first new span keeps
            // the id of the first old span when it starts at the same byte with the same kind:
            // its engine context and its first-row placement stay valid (same predecessor, same
            // start). Every other new span gets a fresh id and borrows a context (session).
            let reused = match (old_mid.first(), new_mid.first()) {
                (Some(o), Some((range, kind)))
                    if o.range.start == range.start
                        && o.kind == *kind
                        && matches!(kind, SpanKind::Body | SpanKind::Heading | SpanKind::Env) =>
                {
                    Some(o.id)
                }
                _ => None,
            };
            for o in old_mid {
                if Some(o.id) == reused {
                    continue;
                }
                outcome.removed.push(o.id);
                outcome.preamble_changed |= o.kind == SpanKind::Preamble;
            }
            for (k, (range, kind)) in new_mid.iter().enumerate() {
                let hash = hash_str(&self.text[range.clone()]);
                let id = match (k, reused) {
                    (0, Some(id)) => {
                        outcome.touched.push(id);
                        id
                    }
                    _ => {
                        let id = ids.next_id();
                        outcome.added.push(id);
                        id
                    }
                };
                outcome.preamble_changed |= *kind == SpanKind::Preamble;
                spans.push(Span {
                    id,
                    range: range.clone(),
                    kind: *kind,
                    hash,
                    last_revision: rev,
                });
            }
        }
        for k in 0..suffix {
            let o = &old_spans[old_spans.len() - suffix + k];
            let (range, kind) = new_units[new_units.len() - suffix + k].clone();
            spans.push(Span {
                id: o.id,
                range,
                kind,
                hash: o.hash,
                last_revision: o.last_revision,
            });
        }
        self.spans = spans;
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_scanning_and_expansion() {
        let starred = "x \\include*{chapters/star} y";
        assert_eq!(find_inputs(starred), vec![(2..26, "chapters/star.tex".to_string(), "include")]);
        assert!(input_targets("% \\include*{hidden}\n\\include*{../hidden}\n\\subfile*{unsupported}").is_empty());
        let text = "\\input{chapters/one}\n% \\input{nope}\n\\include{chapters/two.tex}\n\\input three\n\\input{../x}\n\\input{\\jobname}\n";
        assert_eq!(
            input_targets(text),
            vec!["chapters/one.tex", "chapters/two.tex", "three.tex"]
        );
        let mut files = std::collections::BTreeMap::new();
        files.insert("a.tex".to_string(), "A\\input{b}".to_string());
        files.insert("b.tex".to_string(), "B".to_string());
        assert_eq!(
            expand_inputs("x \\input{a} y \\input{c}", &files),
            "x AB\n\n y \\input{c}"
        );
        assert_eq!(
            transitive_inputs("\\input{a}", &files)
                .into_iter()
                .collect::<Vec<_>>(),
            vec!["a.tex", "b.tex"]
        );
        let mut ids = IdAllocator(0);
        let fb = FileBuf::new("First.\n\nLast one.\n", &mut ids, 1);
        let last = fb.spans.last().unwrap();
        assert_eq!(fast_source(&fb, last, false), "Last one.");
        assert_eq!(fast_source(&fb, last, true), "Last one.\n{}");
        assert_eq!(fast_source(&fb, &fb.spans[0], true), "First.");
        let fb2 = FileBuf::new("Only.\n\n", &mut ids, 1);
        assert_eq!(fast_source(&fb2, &fb2.spans[0], true), "Only.");
        // a block environment ending the file keeps its `\end` last, with or without the final
        // newline, theorem-like environments included
        let fig = "Text.\n\n\\begin{figure}\nx\n\\end{figure} % done\n";
        for text in [fig, fig.trim_end()] {
            let fb = FileBuf::new(text, &mut ids, 1);
            let env = fb.spans.last().unwrap();
            assert_eq!(env.kind, SpanKind::Env);
            assert!(fast_source(&fb, env, true).ends_with("\\end{figure} % done"));
        }
        let thm = "\\begin{theorem}\nx\n\\end{theorem}\n";
        let fb = FileBuf::with_block_envs(thm, &mut ids, 1, vec!["theorem".into()]);
        assert_eq!(fast_source(&fb, &fb.spans[0], true), thm.trim_end());
        // a paragraph with display math is an Env span too, and keeps its trailing space
        let fb = FileBuf::new(
            "We have\n\\begin{equation}\nx\n\\end{equation}\nwhere x is one.\n",
            &mut ids,
            1,
        );
        assert_eq!(fb.spans[0].kind, SpanKind::Env);
        assert!(fast_source(&fb, &fb.spans[0], true).ends_with("one.\n{}"));
    }

    #[test]
    fn body_setup_statements_come_from_files_the_body_reads() {
        // defs.tex is read in the preamble only (the server preamble inlines it already),
        // chap.tex in the body
        let mut texts = std::collections::BTreeMap::new();
        texts.insert(
            "main.tex".to_string(),
            "\\documentclass{article}\n\\input{defs}\n\\begin{document}\n\\input{chap}\n\\end{document}\n"
                .to_string(),
        );
        texts.insert(
            "defs.tex".to_string(),
            "\\newcommand{\\pre}{P}\n".to_string(),
        );
        texts.insert(
            "chap.tex".to_string(),
            "\\newcommand{\\kw}{K}\n\nText \\kw.\n".to_string(),
        );
        assert_eq!(
            body_setup_statements(&texts, "main.tex"),
            vec!["\\newcommand{\\kw}{K}"]
        );
    }
    const DOC: &str = "\\documentclass{book}\n\\usepackage{microtype}\n\\begin{document}\n\\chapter{One}\n\nFirst paragraph\nspanning two lines.\n\nSecond paragraph.\n\n\\begin{itemize}\n\\item a\n\n\\item b\n\\end{itemize}\n\nThird.\n\\end{document}\n";

    #[test]
    fn document_markers_in_verbatim_comments_and_verb_are_text() {
        // a chapter that shows a document in verbatim has no preamble and no trailer
        let chapter = "\\section{Code}\nInline \\verb|\\end{document}| here.\n\n\\begin{verbatim}\n\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n\\end{verbatim}\nAfter.\n% \\begin{document} in a comment\n";
        let kinds: Vec<SpanKind> = segment(chapter, &[]).into_iter().map(|(_, k)| k).collect();
        assert!(
            !kinds.contains(&SpanKind::Preamble) && !kinds.contains(&SpanKind::Trailer),
            "{kinds:?}"
        );
        // the real markers still split a main file
        let main = "\\documentclass{article}\n% \\begin{document} (comment)\n\\begin{document}\nText \\verb|\\end{document}|.\n\\end{document}\nafter\n";
        let spans = segment(main, &[]);
        assert_eq!(spans[0].1, SpanKind::Preamble);
        assert_eq!(
            &main[spans[0].0.clone()],
            "\\documentclass{article}\n% \\begin{document} (comment)\n\\begin{document}\n"
        );
        assert_eq!(spans.last().unwrap().1, SpanKind::Trailer);
        assert!(main[spans.last().unwrap().0.clone()].starts_with("\\end{document}"));
        assert_eq!(blank_verb("a \\verb*+%x+ b"), "a \\verb*     b");
        // a marker inside a verbatim body opened on the same line, or after a verbatim
        // environment closed on it
        assert_eq!(
            find_command("\\begin{verbatim}\\begin{document}\n", "\\begin{document}"),
            None
        );
        assert_eq!(
            find_command(
                "x \\begin{lstlisting}[a] \\end{document}\n",
                "\\end{document}"
            ),
            None
        );
        let two = "\\begin{verbatim}a\\end{verbatim} \\begin{comment}\n\\begin{document}\n\\end{comment}\n";
        assert_eq!(find_command(two, "\\begin{document}"), None);
        let after = "\\begin{verbatim}%x\\end{verbatim}\\begin{document}\n";
        assert_eq!(
            find_command(after, "\\begin{document}"),
            Some(after.find("\\begin{document}").unwrap())
        );
        assert_eq!(blank_verb("\\verbatim"), "\\verbatim");
    }

    #[test]
    fn segments_kinds() {
        let mut ids = IdAllocator(0);
        let fb = FileBuf::new(DOC, &mut ids, 1);
        let kinds: Vec<SpanKind> = fb.spans.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            vec![
                SpanKind::Preamble,
                SpanKind::Heading,
                SpanKind::Body,
                SpanKind::Body,
                SpanKind::Env,
                SpanKind::Body,
                SpanKind::Trailer
            ]
        );
        assert_eq!(
            fb.span_text(fb.spans[2].id).unwrap(),
            "First paragraph\nspanning two lines.\n"
        );
        assert_eq!(fb.line_range(&fb.spans[2]), (6, 7));
    }

    #[test]
    fn crlf_files_segment_like_lf_files() {
        let mut ids = IdAllocator(0);
        let lf = FileBuf::new(DOC, &mut ids, 1);
        let crlf = FileBuf::new(&DOC.replace('\n', "\r\n"), &mut ids, 1);
        let shape = |fb: &FileBuf| -> Vec<(SpanKind, (i64, i64))> {
            fb.spans
                .iter()
                .map(|s| (s.kind, fb.line_range(s)))
                .collect()
        };
        assert_eq!(shape(&lf), shape(&crlf));
    }

    #[test]
    fn edit_inside_paragraph_keeps_ids() {
        let mut ids = IdAllocator(0);
        let mut fb = FileBuf::new(DOC, &mut ids, 1);
        let before: Vec<ParaId> = fb.spans.iter().map(|s| s.id).collect();
        let pos = fb.text.find("spanning").unwrap();
        let out = fb.apply(
            &Edit {
                start_byte: pos,
                end_byte: pos,
                text: "now ".into(),
            },
            &mut ids,
            2,
        );
        let after: Vec<ParaId> = fb.spans.iter().map(|s| s.id).collect();
        assert_eq!(before, after);
        assert_eq!(out.touched, vec![before[2]]);
        assert!(out.added.is_empty() && out.removed.is_empty() && !out.preamble_changed);
        assert_eq!(fb.spans[2].last_revision, 2);
        assert_eq!(fb.spans[3].last_revision, 1);
        assert!(fb.span_text(before[2]).unwrap().contains("now spanning"));
    }

    #[test]
    fn split_and_merge() {
        let mut ids = IdAllocator(0);
        let mut fb = FileBuf::new(DOC, &mut ids, 1);
        let n = fb.spans.len();
        let pos = fb.text.find("spanning").unwrap();
        let before: Vec<ParaId> = fb.spans.iter().map(|s| s.id).collect();
        let out = fb.apply(
            &Edit {
                start_byte: pos,
                end_byte: pos,
                text: "\n\n".into(),
            },
            &mut ids,
            2,
        );
        assert_eq!(fb.spans.len(), n + 1);
        // the first half keeps the paragraph's id, the second half is new
        assert_eq!(out.touched, vec![before[2]]);
        assert!(out.removed.is_empty());
        assert_eq!(out.added.len(), 1);
        assert_eq!(fb.spans[2].id, before[2]);
        assert_eq!(fb.spans[3].id, out.added[0]);
        // merge back by deleting the inserted blank line: the first id survives, the second goes
        let out2 = fb.apply(
            &Edit {
                start_byte: pos,
                end_byte: pos + 2,
                text: String::new(),
            },
            &mut ids,
            3,
        );
        assert_eq!(fb.spans.len(), n);
        assert_eq!(out2.touched, vec![before[2]]);
        assert_eq!(out2.removed, vec![out.added[0]]);
        assert!(out2.added.is_empty());
    }

    #[test]
    fn an_environment_being_typed_does_not_swallow_the_units_after_it() {
        let doc = "\\documentclass{article}\n\\begin{document}\nFirst paragraph.\n\nTarget paragraph.\n\nThird paragraph.\n\n\\begin{proof}\nA proof.\n\nWith two paragraphs.\n\\end{proof}\n\nLast paragraph.\n\\end{document}\n";
        let mut ids = IdAllocator(0);
        let mut fb = FileBuf::new(doc, &mut ids, 1);
        let before: Vec<(ParaId, Range<usize>)> = fb.spans.iter().map(|s| (s.id, s.range.clone())).collect();
        let mut rev = 2;
        let mut at = fb.text.find("Target paragraph.").unwrap() + "Target paragraph.".len();
        // typed key by key: `\begin{equation}` is complete long before its `\end`
        for c in "\n\\begin{equation}\nx\n\\end{equation}".chars() {
            let out = fb.apply(
                &Edit { start_byte: at, end_byte: at, text: c.to_string() },
                &mut ids,
                rev,
            );
            rev += 1;
            at += c.len_utf8();
            assert!(out.removed.is_empty() && out.added.is_empty(), "after {c:?}: {out:?}");
            assert_eq!(out.touched, vec![before[2].0], "after {c:?}");
            assert_eq!(fb.spans.len(), before.len(), "after {c:?}");
            for (k, sp) in fb.spans.iter().enumerate() {
                assert_eq!(sp.id, before[k].0, "after {c:?}");
            }
        }
        // the closed proof is still one unit, the edited paragraph one environment unit
        assert!(fb.span_text(before[4].0).unwrap().contains("With two paragraphs."));
        assert!(fb.span_text(before[2].0).unwrap().ends_with("\\end{equation}\n"));
        // a `\begin` never closed: the units after it keep their own boundaries
        let open = "\\documentclass{article}\n\\begin{document}\n\\begin{itemize}\n\\item a\n\nNext.\n\\end{document}\n";
        let fb2 = FileBuf::new(open, &mut ids, 1);
        let texts: Vec<&str> = fb2.spans.iter().map(|s| fb2.text[s.range.clone()].trim()).collect();
        assert!(texts.contains(&"Next."), "{texts:?}");
    }

    #[test]
    fn closing_an_environment_left_open_matches_a_full_pass() {
        // a closed proof with paragraphs is one unit; with its `\end` deleted the units after
        // the `\begin` stand alone; typing the `\end` again (far from the `\begin`, in a
        // window that does not hold it) must give the single unit back
        let doc = "\\documentclass{article}\n\\begin{document}\nBefore.\n\n\\begin{proof}\nOne.\n\nTwo.\n\nThree.\n\\end{proof}\n\nAfter.\n\n\\section{Next}\nLast.\n\\end{document}\n";
        let mut ids = IdAllocator(0);
        let mut fb = FileBuf::new(doc, &mut ids, 1);
        let end = fb.text.find("\\end{proof}").unwrap();
        fb.apply(&Edit { start_byte: end, end_byte: end + "\\end{proof}".len(), text: String::new() }, &mut ids, 2);
        let ranges = |fb: &FileBuf| fb.spans.iter().map(|s| (s.range.clone(), s.kind)).collect::<Vec<_>>();
        assert_eq!(ranges(&fb), segment(&fb.text, &[]));
        assert!(fb.spans.iter().any(|s| fb.text[s.range.clone()].trim() == "Three."));
        let mut at = end;
        for (k, c) in "\\end{proof}".chars().enumerate() {
            fb.apply(&Edit { start_byte: at, end_byte: at, text: c.to_string() }, &mut ids, 3 + k as u64);
            at += c.len_utf8();
            assert_eq!(ranges(&fb), segment(&fb.text, &[]), "after {c:?}");
        }
        assert!(fb.spans.iter().any(|s| fb.text[s.range.clone()].contains("One.\n\nTwo.\n\nThree.")));
    }

    #[test]
    fn windowed_resegmentation_matches_full_pass() {
        let mut body = String::new();
        for i in 0..3000 {
            if i % 7 == 0 {
                body.push_str(&format!("\\section{{S{i}}}\n\n"));
            }
            if i % 11 == 0 {
                body.push_str("\\begin{itemize}\n\\item a\n\n\\item b\n\\end{itemize}\n\n");
            }
            body.push_str(&format!(
                "Paragraph {i} with some words\nand a second line.\n\n"
            ));
        }
        let doc =
            format!("\\documentclass{{book}}\n\\begin{{document}}\n{body}\\end{{document}}\n");
        let mut ids = IdAllocator(0);
        let mut fb = FileBuf::new(&doc, &mut ids, 1);
        let n = fb.spans.len();
        // many kinds of edits: insert, delete across a boundary, split, merge, inside env
        let probes = [" x", "\n\n", "", "\\emph{y}"];
        let mut t_total = std::time::Duration::ZERO;
        let mut times: Vec<std::time::Duration> = Vec::new();
        // probe positions inside paragraph text (never inside \begin/\end lines, which would turn
        // the rest of the document into one unclosed environment and dominate the timing)
        let anchors: Vec<usize> = fb
            .text
            .match_indices("with some words")
            .map(|(i, _)| i + 5)
            .collect();
        for k in 0..200 {
            let pos = anchors[(k * 7919 + 13) % anchors.len()] + (k % 3);
            let text = probes[k % probes.len()].to_string();
            let del = if k % 5 == 0 { 3 } else { 0 };
            let t0 = std::time::Instant::now();
            fb.apply(
                &Edit {
                    start_byte: pos,
                    end_byte: pos + del,
                    text,
                },
                &mut ids,
                2 + k as u64,
            );
            let dt = t0.elapsed();
            t_total += dt;
            times.push(dt);
            assert_eq!(
                fb.line_starts,
                compute_line_starts(&fb.text),
                "line starts after edit {k}"
            );
            let full = segment(&fb.text, &fb.extra_block_envs);
            let got: Vec<(Range<usize>, SpanKind)> =
                fb.spans.iter().map(|s| (s.range.clone(), s.kind)).collect();
            if got != full {
                let i = got
                    .iter()
                    .zip(full.iter())
                    .position(|(a, b)| a != b)
                    .unwrap_or(got.len().min(full.len()));
                let lo = i.saturating_sub(2);
                panic!("edit {k} at {pos} (del {del}, text {:?}): first mismatch at span {i}\n got: {:?}\nfull: {:?}\ntext around: {:?}",
                    probes[k % probes.len()], &got[lo..(i + 3).min(got.len())], &full[lo..(i + 3).min(full.len())],
                    &fb.text[pos.saturating_sub(60)..(pos + 60).min(fb.text.len())]);
            }
        }
        times.sort();
        eprintln!("200 edits on a {}-byte / {}-span document: median {:?}, mean {:?} per edit (the mean includes edits after a probe broke an \\end{{itemize}}, which makes the rest of the document one span)", fb.text.len(), n, times[100], t_total / 200);
        // the timing bound is a release-build property (debug builds are ~10× slower and also run
        // the debug_assert that recomputes every line start); correctness is checked above either way
        if !cfg!(debug_assertions) {
            assert!(
                times[100] < std::time::Duration::from_micros(250),
                "median per-edit cost {:?}",
                times[100]
            );
        }
    }

    #[test]
    fn same_line_heading_prose_keeps_continued_source_lines() {
        for heading in [
            r"\subsection{Title}",
            r"\subsection*{Title}",
            r"\subsection[Short {title]}{Long {nested} title}",
            r"\subsection{Escaped \{braces\} and \% sign}",
            "\\subsection[Short {]} title]\n{Title % ignored }\ncontinued}",
        ] {
            let body = format!("{heading} Inline prose\ncontinued prose.\n\nSeparate paragraph.\n");
            let source = format!("\\documentclass{{article}}\n\\begin{{document}}\n{body}\\end{{document}}\n");
            let mut ids = IdAllocator(0);
            let mut fb = FileBuf::new(&source, &mut ids, 1);
            let head = &fb.spans[1];
            assert_eq!(head.kind, SpanKind::Heading, "{heading}");
            assert_eq!(fast_source(&fb, head, false), format!("{heading} Inline prose\ncontinued prose."), "{heading}");
            assert_eq!(fb.spans[2].kind, SpanKind::Body);
            let head_id = head.id;
            let at = fb.text.find("continued prose").unwrap();
            fb.apply(&Edit { start_byte: at, end_byte: at, text: "Edited ".into() }, &mut ids, 2);
            assert_eq!(fb.spans[1].id, head_id);
            assert!(fb.span_text(head_id).unwrap().contains("Edited continued prose"));
            assert_eq!(fb.spans.iter().map(|s| (s.range.clone(), s.kind)).collect::<Vec<_>>(), segment(&fb.text, &[]));
        }
    }

    #[test]
    fn capture_boundary_heading_after_display_math() {
        for env in ["equation", "align", "align*"] {
            let paragraph = format!("Estimate follows.\n\\begin{{{env}}}\nx=x\n\\end{{{env}}}\n");
            let source = format!("{paragraph}\\subsection{{Next}}\nOpening paragraph.\n");
            let mut ids = IdAllocator(0);
            let mut fb = FileBuf::new(&source, &mut ids, 1);
            let texts: Vec<_> = fb.spans.iter()
                .map(|s| (fb.text[s.range.clone()].to_string(), s.kind)).collect();
            assert_eq!(texts, vec![
                (paragraph.clone(), SpanKind::Env),
                ("\\subsection{Next}\n".into(), SpanKind::Heading),
                ("Opening paragraph.\n".into(), SpanKind::Body),
            ], "{env}");
            let previous = fb.spans[0].id;
            fb.learn_run_in_headings(&["subsection".into()], &mut ids, 1);
            assert_eq!(fb.spans.len(), 2, "{env}");
            assert_eq!(fb.span_text(previous), Some(paragraph.as_str()));
            assert_eq!(fb.span_text(fb.spans[1].id),
                Some("\\subsection{Next}\nOpening paragraph.\n"));
        }
    }

    #[test]
    fn capture_boundary_run_in_heading_before_block() {
        for env in ["lemma", "proof"] {
            let heading = "\\subsection{Next}\n\n% keep the heading metadata\n";
            let block = format!("\\begin{{{env}}}\nBLOCKCONTROL holds.\n\\end{{{env}}}\n");
            let source = format!("{heading}{block}\nLater paragraph.\n");
            let mut ids = IdAllocator(0);
            let mut fb = FileBuf::with_block_envs(&source, &mut ids, 1, vec![env.into()]);
            fb.learn_run_in_headings(&["subsection".into()], &mut ids, 1);
            let texts: Vec<_> = fb.spans.iter()
                .map(|s| (fb.text[s.range.clone()].to_string(), s.kind)).collect();
            assert_eq!(texts, vec![
                (format!("{heading}{block}"), SpanKind::Env),
                ("Later paragraph.\n".into(), SpanKind::Body),
            ], "{env}");
            let block_id = fb.spans[0].id;
            let later = fb.spans[1].id;
            let at = fb.text.find("BLOCKCONTROL").unwrap();
            let changed = fb.apply(&Edit { start_byte: at, end_byte: at, text: "Edited ".into() }, &mut ids, 2);
            assert_eq!(changed.touched, vec![block_id]);
            assert!(changed.added.is_empty() && changed.removed.is_empty());
            assert_eq!(fb.spans[1].id, later);
        }
    }

    #[test]
    fn captured_run_in_heading_keeps_its_first_paragraph_and_stable_other_ids() {
        let source = "Control paragraph.\n\n\\subsection{Title}\n\n% a comment\nBody starts here.\nContinued prose.\n\nNext paragraph.\n";
        let mut ids = IdAllocator(0);
        let mut fb = FileBuf::new(source, &mut ids, 1);
        let control = fb.spans[0].id;
        let last = fb.spans.last().unwrap().id;
        assert!(fb.learn_run_in_headings(&["subsection".into()], &mut ids, 1));
        assert_eq!(fb.spans.len(), 3);
        assert_eq!(fb.spans[0].id, control);
        assert_eq!(fb.spans[2].id, last);
        assert_eq!(fb.span_text(fb.spans[1].id), Some("\\subsection{Title}\n\n% a comment\nBody starts here.\nContinued prose.\n"));
        assert!(!fb.learn_run_in_headings(&["subsection".into()], &mut ids, 1));
        let at = fb.text.find("Continued").unwrap();
        fb.apply(&Edit { start_byte: at, end_byte: at, text: "Edited ".into() }, &mut ids, 2);
        assert_eq!(fb.spans.len(), 3);
        assert!(fb.span_text(fb.spans[1].id).unwrap().contains("Edited Continued"));
        let (full, _) = segment_lenient(&fb.text, &[], &fb.run_in_headings);
        assert_eq!(fb.spans.iter().map(|s| (s.range.clone(), s.kind)).collect::<Vec<_>>(), full);
    }

    #[test]
    fn inline_heading_prose_stops_before_the_next_heading() {
        let source = "\\subsection{Title} Inline prose\ncontinued prose.\n\\section{Next}\nFollowing prose.\n";
        let spans = segment(source, &[]);
        assert_eq!(spans.iter().map(|(_, kind)| *kind).collect::<Vec<_>>(),
            vec![SpanKind::Heading, SpanKind::Heading, SpanKind::Body]);
        assert_eq!(&source[spans[0].0.clone()], "\\subsection{Title} Inline prose\ncontinued prose.\n");
        assert_eq!(&source[spans[1].0.clone()], "\\section{Next}\n");
    }

    #[test]
    fn heading_only_lines_keep_following_prose_separate() {
        for heading in [
            r"\subsection{Title}",
            r"\subsection*{Nested {title}} % only a comment",
            r"\subsection{Title}\label{sec:title} % only a label",
            "\\subsection[Short\n{title}]{Long % ignored }\n title}",
        ] {
            let source = format!("{heading}\nFollowing prose.\n\n");
            let spans = segment(&source, &[]);
            assert_eq!(spans.len(), 2, "{heading}");
            assert_eq!((&source[spans[0].0.clone()].trim_end(), spans[0].1), (&heading, SpanKind::Heading));
            assert_eq!(spans[1].1, SpanKind::Body);
        }
    }

    #[test]
    fn heading_and_environment_splits() {
        let doc = "\\documentclass{book}\n\\begin{document}\n\\section{Title\nover two lines}\nFirst paragraph after the heading.\nSecond line.\n\nIntro:\n\\begin{itemize}\n\\item a\n\\end{itemize}\nText after the list.\n\nMath \\begin{equation} x \\end{equation} stays\ntogether.\n\\end{document}\n";
        let mut ids = IdAllocator(0);
        let fb = FileBuf::new(doc, &mut ids, 1);
        let texts: Vec<(&str, SpanKind)> = fb
            .spans
            .iter()
            .map(|s| (fb.text[s.range.clone()].trim_end(), s.kind))
            .collect();
        assert_eq!(
            texts[1],
            ("\\section{Title\nover two lines}", SpanKind::Heading)
        );
        assert_eq!(
            texts[2],
            (
                "First paragraph after the heading.\nSecond line.",
                SpanKind::Body
            )
        );
        assert_eq!(
            texts[3],
            (
                "Intro:\n\\begin{itemize}\n\\item a\n\\end{itemize}",
                SpanKind::Env
            )
        );
        assert_eq!(texts[4], ("Text after the list.", SpanKind::Body));
        assert_eq!(
            texts[5],
            (
                "Math \\begin{equation} x \\end{equation} stays\ntogether.",
                SpanKind::Env
            )
        );
        assert_eq!(fb.spans.len(), 7);
    }

    #[test]
    fn appendix_environment_segments_child_units_and_keeps_edit_ids() {
        let doc = "\\documentclass{article}\n\\begin{document}\nMain text.\n\n\\begin{appendix}\n\\section{First}\n\\begin{REV}\n\\begin{proof}\nAppendix A proof.\n\\end{proof}\n\\end{REV}\n\n\\section{Second}\n\\begin{OLD}\n\\begin{proof}\nAppendix B proof.\n\\end{proof}\n\\end{OLD}\n\\end{appendix}\n\\end{document}\n";
        let mut ids = IdAllocator(0);
        let mut fb = FileBuf::new(doc, &mut ids, 1);
        let a = fb
            .spans
            .iter()
            .find(|s| fb.text[s.range.clone()].contains("Appendix A proof"))
            .unwrap()
            .clone();
        let b = fb
            .spans
            .iter()
            .find(|s| fb.text[s.range.clone()].contains("Appendix B proof"))
            .unwrap()
            .clone();
        assert_ne!(a.id, b.id);
        assert_eq!(
            fb.text[a.range.clone()].trim(),
            "\\begin{REV}\n\\begin{proof}\nAppendix A proof.\n\\end{proof}\n\\end{REV}"
        );
        assert_eq!(
            fb.spans
                .iter()
                .filter(|s| s.kind == SpanKind::Heading)
                .count(),
            2
        );
        for boundary in ["\\begin{appendix}", "\\end{appendix}"] {
            assert!(fb
                .spans
                .iter()
                .any(|s| fb.text[s.range.clone()].trim() == boundary));
        }
        let pos = fb.text.find("Appendix A proof").unwrap() + "Appendix A".len();
        let outcome = fb.apply(
            &Edit {
                start_byte: pos,
                end_byte: pos,
                text: "x".into(),
            },
            &mut ids,
            2,
        );
        assert_eq!(outcome.touched, vec![a.id]);
        assert!(outcome.added.is_empty() && outcome.removed.is_empty());
        assert_eq!(fb.span(b.id).unwrap().id, b.id);
        let got: Vec<_> = fb.spans.iter().map(|s| (s.range.clone(), s.kind)).collect();
        assert_eq!(got, segment(&fb.text, &[]));
    }

    #[test]
    fn wrapped_block_boundary_survives_the_outer_environment() {
        let doc = "\\begin{REV}\n\\begin{proof}\nProof text.\n\\end{proof}\n\\end{REV}\n\\begin{OLD}\n\\begin{proof}\nOther proof.\n\\end{proof}\n\\end{OLD}\n\\begin{equation}\nx=x\n\\end{equation}\n";
        let units = segment(doc, &[]);
        let texts: Vec<_> = units
            .iter()
            .map(|(range, _)| doc[range.clone()].trim())
            .collect();
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert_eq!(
            texts[0],
            "\\begin{REV}\n\\begin{proof}\nProof text.\n\\end{proof}\n\\end{REV}"
        );
        assert_eq!(
            texts[1],
            "\\begin{OLD}\n\\begin{proof}\nOther proof.\n\\end{proof}\n\\end{OLD}"
        );
        assert_eq!(texts[2], "\\begin{equation}\nx=x\n\\end{equation}");
    }

    #[test]
    fn inline_picture_stays_in_its_paragraph() {
        let mut ids = IdAllocator(0);
        let text = "\\documentclass{article}\n\\begin{document}\nAn inline \\begin{tikzpicture}\\draw (0,0)--(1,0);\\end{tikzpicture} picture\nand more text.\n\n\\begin{tikzpicture}\n\\draw (0,0)--(1,0);\n\\end{tikzpicture}\nText after a block picture.\n\\end{document}\n";
        let fb = FileBuf::new(text, &mut ids, 1);
        let texts: Vec<(&str, SpanKind)> = fb
            .spans
            .iter()
            .map(|s| (fb.text[s.range.clone()].trim_end(), s.kind))
            .collect();
        assert_eq!(
            texts[1],
            (
                "An inline \\begin{tikzpicture}\\draw (0,0)--(1,0);\\end{tikzpicture} picture\nand more text.",
                SpanKind::Body
            )
        );
        assert_eq!(
            texts[2],
            (
                "\\begin{tikzpicture}\n\\draw (0,0)--(1,0);\n\\end{tikzpicture}",
                SpanKind::Env
            )
        );
        assert_eq!(texts[3], ("Text after a block picture.", SpanKind::Body));
    }

    #[test]
    fn preamble_edit_flagged() {
        let mut ids = IdAllocator(0);
        let mut fb = FileBuf::new(DOC, &mut ids, 1);
        let pos = fb.text.find("microtype").unwrap();
        let out = fb.apply(
            &Edit {
                start_byte: pos,
                end_byte: pos + 9,
                text: "xcolor".into(),
            },
            &mut ids,
            2,
        );
        assert!(out.preamble_changed);
    }
}
