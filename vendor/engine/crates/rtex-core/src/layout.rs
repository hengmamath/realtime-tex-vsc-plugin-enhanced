//! Versioned layout store: engine units (contexts + row placements) from the latest background
//! pass, their mapping to host spans, page display lists, labels, and fragment construction.

use crate::capture::{CaptureResult, CapturedParagraph, CapturedUnit, Placement};
use crate::document::{ParaId, Revision};
use rtex_dl::{DisplayList, Item, Line, Sp};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize)]
pub struct Fragment {
    pub page: i64,
    /// 1-based inclusive range of the unit's rows on this page.
    pub first_line: i64,
    pub last_line: i64,
    /// x of the first row of the fragment (page coordinates).
    pub x: Sp,
    /// Per-row x positions (page coordinates), parallel to `baselines`.
    pub xs: Vec<Sp>,
    pub baselines: Vec<Sp>,
    /// Rows beyond the cached placements were extrapolated from the fast box's own geometry.
    pub approximate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowBox {
    pub(crate) page: i64,
    pub(crate) x: Sp,
    pub(crate) right: Sp,
    pub(crate) top: Sp,
    pub(crate) bottom: Sp,
}

impl RowBox {
    fn from_row(page: i64, x: Sp, baseline: Sp, row: &Line) -> Option<Self> {
        let rect = Self {
            page, x, right: x.checked_add(row.w)?,
            top: baseline.checked_sub(row.h)?, bottom: baseline.checked_add(row.d)?,
        };
        (rect.right >= rect.x && rect.bottom >= rect.top).then_some(rect)
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.page == other.page
            && (self.right == self.x || other.right == other.x
                || (self.x < other.right && other.x < self.right))
            && self.top < other.bottom && other.top < self.bottom
    }
}

/// What the host recorded about a span when a pass was started.
#[derive(Debug, Clone)]
pub struct SnapshotSpan {
    pub id: ParaId,
    pub file: String,
    pub first_line: i64,
    pub last_line: i64,
    pub last_revision: Revision,
    pub background_only: bool,
    /// A structure in the span was still unfinished (an unclosed `$`, `\[`, `\begin`, brace):
    /// the pass typeset TeX's error recovery for it.
    pub unfinished: bool,
    /// What the fast path compiles for the span as the pass typeset it (`document::fast_source`
    /// of the snapshot: trailing newline removed, `\input` end-of-file space reproduced); the
    /// probe compile replays exactly this.
    pub text: String,
}

/// A capture unit with the derived data the session needs.
#[derive(Debug, Clone)]
pub struct EngineUnit {
    pub uid: i64,
    pub captured: CapturedUnit,
    /// The unit's first paragraph (source of the line-breaking parameters for "par" units).
    pub first_para: Option<CapturedParagraph>,
    /// Node flags merged over the unit's paragraphs.
    pub flags: BTreeMap<String, i64>,
    /// (groupcode, nest) of every member paragraph.
    pub members: Vec<(String, i64)>,
    pub span: Option<ParaId>,
    /// Capture unit ids this unit is made of: one, or consecutive heading/paragraph units that
    /// share a source span (`{\Large Title\par}` followed by a line of text), typeset as one box.
    pub uids: Vec<i64>,
}

impl EngineUnit {
    pub fn kind(&self) -> &str {
        &self.captured.kind
    }
    /// Does the unit have a replayable context? Environment and heading units always (their
    /// state is captured when they open); a paragraph unit when one of its paragraphs has a
    /// `para/begin` record, or when it was opened by `para/begin` itself (a paragraph that
    /// opens with display math has no line-broken text before the display, but the unit's
    /// own record holds the state at that point).
    pub fn has_context(&self) -> bool {
        self.captured.kind != "par"
            || self
                .first_para
                .as_ref()
                .map(|p| p.begin.is_some())
                .unwrap_or(false)
            || self
                .captured
                .nfss
                .family
                .as_deref()
                .map(|f| !f.is_empty())
                .unwrap_or(false)
    }

    /// Counters the unit advanced in the last pass (name → value at its end).
    pub fn advanced(&self) -> BTreeMap<String, i64> {
        self.captured.advanced.clone().unwrap_or_default()
    }
    pub fn name(&self) -> Option<&str> {
        self.captured.name.as_deref()
    }
    pub fn rows(&self) -> i64 {
        self.captured.placements.len() as i64
    }
    pub fn baselineskip(&self) -> Sp {
        let g = self
            .first_para
            .as_ref()
            .map(|p| &p.glues)
            .unwrap_or(&self.captured.glues);
        g.get("baselineskip")
            .and_then(|v| v.first())
            .map(|v| *v as i64)
            .unwrap_or(0)
    }
    /// The context object the fast server replays before typesetting this unit.
    pub fn context_json(&self) -> serde_json::Value {
        let c = &self.captured;
        let (ints, dims, glues, parshape) = match &self.first_para {
            Some(p) if c.kind == "par" => (&p.ints, &p.dims, &p.glues, &p.parshape),
            _ => (&c.ints, &c.dims, &c.glues, &c.parshape),
        };
        let (nfss, color) = match self.first_para.as_ref().and_then(|p| p.begin.as_ref()) {
            Some(b) if c.kind == "par" => (b.nfss.clone(), b.color.clone()),
            _ => (c.nfss.clone(), c.color.clone()),
        };
        serde_json::json!({
            "kind": c.kind, "name": c.name,
            "ints": ints, "dims": dims, "glues": glues, "parshape": parshape,
            "everypar": c.everypar, "nobreak": c.nobreak, "afterindent": c.afterindent, "noskipsec": c.noskipsec,
            "counters": c.abs_counters, "thefmt": c.abs_thefmt, "macros": c.abs_macros,
            "begin": { "nfss": nfss, "color": color },
        })
    }
}

/// Snapshot spans of a file buffer (what the session records when a pass starts).
pub fn snapshot_spans_of(
    fb: &crate::document::FileBuf,
    file: &str,
    policy: &crate::eligibility::Policy,
    file_is_inputted: bool,
) -> Vec<SnapshotSpan> {
    use crate::document::SpanKind;
    fb.spans
        .iter()
        .map(|sp| {
            let (a, b) = fb.line_range(sp);
            let text = &fb.text[sp.range.clone()];
            let reasons: Vec<_> = crate::eligibility::classify_source(text, policy).1.into_iter()
                .filter(|r| !matches!(r, crate::eligibility::Reason::RunInHeading(name)
                    if fb.run_in_headings.contains(name)))
                .collect();
            let background_only =
                matches!(sp.kind, SpanKind::Preamble | SpanKind::Trailer) || !reasons.is_empty();
            let unfinished = reasons.iter().any(crate::eligibility::Reason::is_unfinished);
            SnapshotSpan {
                id: sp.id,
                file: file.to_string(),
                first_line: a,
                last_line: b,
                last_revision: sp.last_revision,
                background_only,
                unfinished,
                text: crate::document::fast_source(fb, sp, file_is_inputted),
            }
        })
        .collect()
}

#[derive(Debug, Default)]
pub struct LayoutStore {
    pub layout_version: u64,
    pub context_revision: u64,
    /// `source_revision` of the snapshot the latest layout was compiled from.
    pub snapshot_revision: Revision,
    /// A final, error-free pass captured the current source when this layout was installed.
    pub(crate) clean_final_capture: bool,
    pub units: Vec<EngineUnit>,
    pub by_span: HashMap<ParaId, usize>,
    pub pages: BTreeMap<i64, DisplayList>,
    pub page_hashes: BTreeMap<i64, u64>,
    pub snapshot_spans: Vec<SnapshotSpan>,
    /// Span id → index into `snapshot_spans`.
    snapshot_index: HashMap<ParaId, usize>,
    pub capture_dir: Option<std::path::PathBuf>,
    pub pdf: Option<std::path::PathBuf>,
    /// `\newlabel`/`\bibcite` definitions of the pass (name, value) for the server's `\ref`/`\cite`.
    pub labels: Arc<Vec<(String, String)>>,
    pub labels_hash: u64,
    /// Spans this layout typesets or reports wrongly (`mark_unsettled`): once one compiles
    /// cleanly live, a pass brings the layout and its diagnostics up to date.
    pub unsettled: std::collections::HashSet<ParaId>,
    /// An error the layout reported has no line in a known span: any clean live result may be
    /// the one that fixed it.
    pub unsettled_any: bool,
}

/// Normalize source metadata to files actually loaded by the session. Absolute paths are
/// accepted only beneath the exact compiling source root; package/driver locations vanish.
/// Live tag-0 anchors have an empty file and count the replay head as line one.
pub(crate) fn normalize_source_anchors<'a>(
    dl: &mut DisplayList,
    known_files: impl Iterator<Item = &'a str>,
    source_root: Option<&std::path::Path>,
    live_origin: Option<(&str, i64, usize)>,
) {
    let known: std::collections::BTreeSet<&str> = known_files.collect();
    for row in &mut dl.lines {
        row.source_anchors.retain_mut(|a| {
            if a.line <= 0 || !matches!(a.kind.as_str(), "g" | "mg" | "mr") {
                return false;
            }
            if a.kind == "mr" {
                match (a.start_column, a.end_line, a.end_column, a.y) {
                    (Some(start), Some(end), Some(col), Some(_))
                        if start >= 0 && col >= 0 && end >= a.line
                            && (end > a.line || col > start) => {},
                    _ => return false,
                }
            }
            if a.file.is_empty() {
                let Some((file, first_line, source_lines)) = live_origin else {
                    return false;
                };
                if a.line < 2 || a.line > source_lines as i64 + 1 {
                    return false;
                }
                if a.end_line.is_some_and(|end| end > source_lines as i64 + 1) { return false; }
                a.file = file.to_string();
                a.line += first_line - 2;
                if let Some(end) = &mut a.end_line { *end += first_line - 2; }
                return known.contains(a.file.as_str());
            }
            let key = crate::paths::key(&a.file);
            let key = key.trim_start_matches("./");
            if known.contains(key) {
                a.file = key.to_string();
                return true;
            }
            if let Some(root) = source_root {
                if let Ok(relative) = std::path::Path::new(key).strip_prefix(root) {
                    let file = crate::paths::tex(relative);
                    if known.contains(file.as_str()) {
                        a.file = file;
                        return true;
                    }
                }
            }
            false
        });
    }
}

impl LayoutStore {
    /// Install a finished capture pass. Maps units to spans by their first source line inside
    /// the snapshot's span line ranges (exactly one unit per span for a fast-eligible mapping).
    pub fn install(
        &mut self,
        cap: &CaptureResult,
        snapshot: Vec<SnapshotSpan>,
        snapshot_revision: Revision,
    ) -> anyhow::Result<Vec<i64>> {
        self.install_with_aliases(cap, snapshot, snapshot_revision, &HashMap::new())
    }

    pub(crate) fn install_with_aliases(
        &mut self,
        cap: &CaptureResult,
        snapshot: Vec<SnapshotSpan>,
        snapshot_revision: Revision,
        aliases: &HashMap<&str, &str>,
    ) -> anyhow::Result<Vec<i64>> {
        self.layout_version += 1;
        self.context_revision += 1;
        self.snapshot_revision = snapshot_revision;
        self.units.clear();
        self.by_span.clear();
        let paras: HashMap<i64, &CapturedParagraph> =
            cap.json.paragraphs.iter().map(|p| (p.seq, p)).collect();
        let mut per_span_count: HashMap<ParaId, usize> = HashMap::new();
        for u in &cap.json.units {
            let file = u.file.clone().unwrap_or_else(|| "./main.tex".into());
            let file = crate::paths::key(&file);
            let file = file.trim_start_matches("./");
            let file = aliases.get(file).copied().unwrap_or(file);
            let mut span = None;
            for s in &snapshot {
                if s.file == file && u.begin_line >= s.first_line && u.begin_line <= s.last_line {
                    span = Some(s.id);
                    break;
                }
            }
            if span.is_none() {
                // a unit that begins on a blank line between two spans: it belongs to the next
                // span when it extends into it (the engine reported the paragraph a line early,
                // seen after \newpage in standby passes), otherwise to the previous one (a macro
                // at the end of its last line read ahead before producing the unit: hyperref's
                // \maketitle wrapper)
                let next = if u.kind == "par" {
                    snapshot
                        .iter()
                        .find(|s| {
                            s.file == file
                                && s.first_line > u.begin_line
                                && u.end_line.unwrap_or(u.begin_line) >= s.first_line
                        })
                        .map(|s| s.id)
                } else {
                    None
                };
                span = next.or_else(|| {
                    snapshot
                        .iter()
                        .find(|s| s.file == file && s.last_line + 1 == u.begin_line)
                        .map(|s| s.id)
                });
            }
            if let Some(id) = span {
                *per_span_count.entry(id).or_default() += 1;
            }
            let mut flags: BTreeMap<String, i64> = BTreeMap::new();
            let mut members = Vec::new();
            for seq in &u.seqs {
                if let Some(p) = paras.get(seq) {
                    for (k, v) in &p.flags {
                        *flags.entry(k.clone()).or_default() += v;
                    }
                    members.push((p.groupcode.clone(), p.nest));
                }
            }
            // the unit's body paragraph: the first member at the unit's own nesting level with a
            // para/begin record (footnote text and \parbox contents are line-broken earlier, at
            // deeper levels)
            let first_para = u
                .seqs
                .iter()
                .filter_map(|s| paras.get(s))
                .find(|p| p.nest == 1 && p.begin.is_some())
                .or_else(|| {
                    u.seqs
                        .iter()
                        .filter_map(|s| paras.get(s))
                        .find(|p| p.begin.is_some())
                })
                .or_else(|| u.seqs.first().and_then(|s| paras.get(s)))
                .map(|p| (*p).clone());
            self.units.push(EngineUnit {
                uid: u.uid,
                captured: u.clone(),
                first_para,
                flags,
                members,
                span,
                uids: vec![u.uid],
            });
        }
        // Composite units replay all member rows from the first context. A pending run-in
        // heading must also replay with its following block, before its everypar is armed.
        let mut idx_by_span: HashMap<ParaId, Vec<usize>> = HashMap::new();
        for (i, eu) in self.units.iter().enumerate() {
            if let Some(id) = eu.span {
                idx_by_span.entry(id).or_default().push(i);
            }
        }
        let mut merged_away: Vec<usize> = Vec::new();
        for (id, idxs) in idx_by_span.iter() {
            let source_span = snapshot.iter().find(|s| s.id == *id).unwrap();
            let pending_run_in_block = idxs.len() == 2 && idxs[1] == idxs[0] + 1 && {
                let heading = &self.units[idxs[0]].captured;
                let block = &self.units[idxs[1]].captured;
                heading.kind == "heading" && heading.runin && heading.nest == 0
                    && heading.placements.is_empty()
                    && block.kind == "env" && block.nest == 0 && !block.placements.is_empty()
                    && !crate::eligibility::FLOAT_ENVS.contains(&block.name.as_deref().unwrap_or(""))
                    && block.end_line.is_some_and(|end| end <= source_span.last_line)
            };
            if idxs.len() < 2
                || (!pending_run_in_block && !idxs.iter().enumerate().all(|(k, i)| {
                    let c = &self.units[*i].captured;
                    (c.kind == "par" && c.nest == 1)
                        || (k == 0 && c.kind == "heading" && c.nest == 0 && !c.runin
                            && idxs.windows(2).all(|pair| pair[1] == pair[0] + 1))
                }))
                || (self.units[idxs[0]].captured.kind == "heading" && idxs.iter().any(|i| {
                    let c = &self.units[*i].captured;
                    c.kind == "par" && snapshot.iter().any(|s| {
                        s.id != *id && s.file == source_span.file
                            && s.first_line <= c.end_line.unwrap_or(c.begin_line)
                            && s.last_line >= c.begin_line
                    })
                }))
            {
                continue;
            }
            let mut idxs = idxs.clone();
            idxs.sort();
            let (first, rest) = idxs.split_first().unwrap();
            let mut placements = Vec::new();
            let mut seqs = Vec::new();
            let mut members = Vec::new();
            let mut flags: BTreeMap<String, i64> = BTreeMap::new();
            let mut end_line = None;
            let mut uids = Vec::new();
            let mut advanced: BTreeMap<String, i64> = BTreeMap::new();
            for i in rest {
                let u = &self.units[*i];
                if let Some(a) = &u.captured.advanced {
                    advanced.extend(a.iter().map(|(k, v)| (k.clone(), *v)));
                }
                placements.extend(u.captured.placements.iter().cloned());
                seqs.extend(u.captured.seqs.iter().cloned());
                members.extend(u.members.iter().cloned());
                for (k, v) in &u.flags {
                    *flags.entry(k.clone()).or_default() += v;
                }
                end_line = u.captured.end_line.or(end_line);
                uids.push(u.uid);
                merged_away.push(*i);
            }
            let f = &mut self.units[*first];
            f.captured.placements.extend(placements);
            for (k, p) in f.captured.placements.iter_mut().enumerate() {
                p.row = k as i64 + 1;
            }
            f.captured.rows = f.captured.placements.len() as i64;
            f.captured.seqs.extend(seqs);
            f.members.extend(members);
            for (k, v) in flags {
                *f.flags.entry(k).or_default() += v;
            }
            if end_line.is_some() {
                f.captured.end_line = end_line;
            }
            if !advanced.is_empty() {
                let mut all = f.captured.advanced.take().unwrap_or_default();
                all.extend(advanced);
                f.captured.advanced = Some(all);
            }
            f.uids.extend(uids);
            per_span_count.insert(*id, 1);
        }
        for i in merged_away {
            self.units[i].span = None;
        }
        for (i, eu) in self.units.iter_mut().enumerate() {
            if let Some(id) = eu.span {
                if per_span_count.get(&id).copied().unwrap_or(0) == 1 {
                    self.by_span.insert(id, i);
                } else {
                    eu.span = None; // ambiguous: several units for one span
                }
            }
        }
        let mut changed = Vec::new();
        let mut new_pages = BTreeMap::new();
        let mut new_hashes = BTreeMap::new();
        for n in 1..=cap.json.pages {
            let mut dl = cap.page(n)?;
            normalize_source_anchors(
                &mut dl,
                snapshot.iter().map(|s| s.file.as_str()).chain(aliases.keys().copied()),
                cap.json.source_root.as_deref().map(std::path::Path::new),
                None,
            );
            if !aliases.is_empty() {
                for anchor in dl.lines.iter_mut().flat_map(|l| &mut l.source_anchors) {
                    if let Some(key) = aliases.get(anchor.file.as_str()) {
                        anchor.file = (*key).to_owned();
                    }
                }
            }
            // Anchors can change while the ink is identical (comments/newlines were edited).
            // Include those changes in delivery, but not the snapshot revision by itself.
            dl.source_revision = None;
            let h = crate::document::hash_str(&serde_json::to_string(&dl)?);
            if self.page_hashes.get(&n) != Some(&h) {
                changed.push(n);
            }
            new_hashes.insert(n, h);
            if dl.lines.iter().any(|l| !l.source_anchors.is_empty()) {
                dl.source_revision = Some(snapshot_revision);
            }
            new_pages.insert(n, dl);
        }
        for old in self.page_hashes.keys() {
            if !new_hashes.contains_key(old) {
                changed.push(*old);
            }
        }
        self.pages = new_pages;
        self.page_hashes = new_hashes;
        self.snapshot_index = snapshot
            .iter()
            .enumerate()
            .map(|(i, sp)| (sp.id, i))
            .collect();
        self.snapshot_spans = snapshot;
        self.capture_dir = Some(cap.out_dir.clone());
        self.pdf = Some(cap.pdf.clone());
        let labels =
            crate::background::read_aux_labels(&cap.out_dir.join(format!("{}.aux", cap.jobname)));
        self.labels_hash = crate::document::hash_str(&format!("{labels:?}"));
        self.labels = Arc::new(labels);
        Ok(changed)
    }

    pub fn unit(&self, id: ParaId) -> Option<&EngineUnit> {
        self.by_span.get(&id).map(|i| &self.units[*i])
    }

    /// The height of page `page` as the installed pass shipped it, when known.
    pub fn page_height(&self, page: i64) -> Option<Sp> {
        self.pages.get(&page).and_then(|d| d.page_height)
    }

    /// Does every row of `frags` sit on its page (a baseline strictly inside the page, after
    /// the top margin and before the bottom edge)? A borrowed or relative placement is a
    /// guess; one that lands above the page top or past its bottom is not trusted (the unit
    /// waits for the pass instead of drawing an overlay in the wrong place). Pages whose height
    /// is unknown are not checked.
    pub fn fragments_on_page(&self, frags: &[Fragment]) -> bool {
        for f in frags {
            let Some(h) = self.page_height(f.page) else {
                continue;
            };
            for &b in &f.baselines {
                if b <= 0 || b >= h {
                    return false;
                }
            }
        }
        true
    }

    /// Every fast row must have exactly one placement; empty warm-up rows paint no ink.
    pub(crate) fn placed_rows(fast: &DisplayList, frags: &[Fragment]) -> Option<Vec<RowBox>> {
        let mut seen = vec![false; fast.lines.len()];
        let mut placed = Vec::new();
        for fragment in frags {
            let count = fragment.baselines.len();
            let first = usize::try_from(fragment.first_line).ok()?.checked_sub(1)?;
            if count == 0 || fragment.xs.len() != count
                || usize::try_from(fragment.last_line).ok()? != first.checked_add(count)?
            { return None; }
            for (offset, (&x, &baseline)) in fragment.xs.iter().zip(&fragment.baselines).enumerate() {
                let index = first.checked_add(offset)?;
                let visited = seen.get_mut(index)?;
                if *visited { return None; }
                *visited = true;
                let row = fast.lines.get(index)?;
                if row.h == 0 && row.d == 0 { continue; }
                placed.push(RowBox::from_row(fragment.page, x, baseline, row)?);
            }
        }
        seen.iter().all(|seen| *seen).then_some(placed)
    }

    // Keep padding and page-local bridging identical to webview/links.ts::rowBands.
    fn clear_bands(fast: &DisplayList, frags: &[Fragment], placed: &[RowBox]) -> Option<Vec<RowBox>> {
        const PT: Sp = 65536;
        let mut ink = placed.iter();
        let mut previous = HashMap::<i64, (Sp, Sp)>::new();
        let mut bands = Vec::new();
        for fragment in frags {
            let first = usize::try_from(fragment.first_line).ok()?.checked_sub(1)?;
            for (offset, &baseline) in fragment.baselines.iter().enumerate() {
                let row = fast.lines.get(first.checked_add(offset)?)?;
                if row.h == 0 && row.d == 0 { continue; }
                let mut band = *ink.next()?;
                band.x = band.x.checked_sub(PT)?;
                band.right = band.right.checked_add(PT)?;
                band.top = band.top.checked_sub(PT)?;
                band.bottom = baseline.checked_add(row.d.max(3 * PT))?;
                let bridge_limit = row.h.checked_add(row.d)?.checked_add(2 * PT)?.checked_mul(4)?;
                if let Some(&(previous_base, previous_bottom)) = previous.get(&fragment.page) {
                    if baseline > previous_base && baseline.checked_sub(previous_base)? < bridge_limit {
                        band.top = band.top.min(previous_bottom);
                    }
                }
                previous.insert(fragment.page, (baseline, band.bottom));
                bands.push(band);
            }
        }
        ink.next().is_none().then_some(bands)
    }

    /// Compare with current painted occupancy: hidden capture rows have live replacements
    /// (or their source was deleted), and the caller omits this unit's own live replacement.
    pub(crate) fn live_rows_fit(&self, id: ParaId, fast: &DisplayList, frags: &[Fragment],
        ignored_captured_uids: &HashSet<i64>, other_live_rows: &[RowBox]) -> bool {
        let Some(placed) = Self::placed_rows(fast, frags) else { return false; };
        let Some(bands) = Self::clear_bands(fast, frags, &placed) else { return false; };
        let own = self.unit(id).map(|u| u.uids.as_slice()).unwrap_or(&[]);
        for (rect, band) in placed.iter().zip(&bands) {
            let Some(page) = self.pages.get(&rect.page) else { return false; };
            let (Some(width), Some(height)) = (page.page_width, page.page_height) else { return false; };
            if width <= 0 || height <= 0 || rect.x < 0 || rect.top < 0
                || rect.right > width || rect.bottom > height { return false; }
            for row in page.lines.iter().filter(|row| !own.contains(&row.unit)
                && !ignored_captured_uids.contains(&row.unit) && (row.h != 0 || row.d != 0)) {
                let Some(other) = RowBox::from_row(rect.page, row.x, row.y, row) else { return false; };
                if band.overlaps(&other) { return false; }
            }
            // All live overlays are redrawn after the clears, so only their ink must be disjoint.
            for other in other_live_rows.iter().filter(|other| other.page == rect.page) {
                if other.right < other.x || other.bottom < other.top { return false; }
                if rect.overlaps(other) { return false; }
            }
        }
        true
    }

    /// What the host recorded about span `id` when the installed pass was started.
    /// Record what this layout got wrong: spans the pass saw unfinished, and spans with an
    /// error (`(file, line)` of each, as the log names them). A line between two spans belongs
    /// to the one before it: TeX reports a missing `$` at the blank line ending the paragraph.
    pub fn mark_unsettled<'a>(&mut self, errors: impl Iterator<Item = (Option<&'a str>, Option<i64>)>) {
        self.unsettled = self
            .snapshot_spans
            .iter()
            .filter(|sp| sp.unfinished)
            .map(|sp| sp.id)
            .collect();
        self.unsettled_any = false;
        for (file, line) in errors {
            let (Some(file), Some(line)) = (file, line) else {
                self.unsettled_any = true;
                continue;
            };
            let key = crate::paths::key(file);
            let key = key.trim_start_matches("./");
            let same_file = |sp: &&SnapshotSpan| {
                key == sp.file
                    || key
                        .strip_suffix(sp.file.as_str())
                        .is_some_and(|dir| dir.ends_with('/'))
            };
            // the longest matching name (`chapters/main.tex` before `main.tex`)
            let Some(name) = self
                .snapshot_spans
                .iter()
                .filter(same_file)
                .map(|sp| sp.file.as_str())
                .max_by_key(|f| f.len())
            else {
                self.unsettled_any = true;
                continue;
            };
            match self
                .snapshot_spans
                .iter()
                .filter(|sp| sp.file == name && sp.first_line <= line)
                .max_by_key(|sp| sp.first_line)
            {
                Some(sp) => {
                    self.unsettled.insert(sp.id);
                }
                None => self.unsettled_any = true,
            }
        }
    }

    /// The pass that made this layout saw span `id` unfinished.
    pub fn snapshot_unfinished(&self, id: ParaId) -> bool {
        self.snapshot_span(id).is_some_and(|sp| sp.unfinished)
    }

    pub fn snapshot_span(&self, id: ParaId) -> Option<&SnapshotSpan> {
        self.snapshot_index
            .get(&id)
            .map(|i| &self.snapshot_spans[*i])
    }

    /// The text of span `id` as the installed pass typeset it.
    pub fn snapshot_text(&self, id: ParaId) -> Option<&str> {
        self.snapshot_index
            .get(&id)
            .map(|i| self.snapshot_spans[*i].text.as_str())
    }

    /// Compare row boxes and spacing, allowing a new origin on every captured page.
    /// Glyphs and horizontal widths may change without moving subsequent content.
    pub fn geometry_changed(&self, id: ParaId, fast: &DisplayList) -> bool {
        let Some(unit) = self.unit(id) else { return true; };
        let placements = &unit.captured.placements;
        if placements.is_empty() || placements.len() != fast.lines.len() || unit.uids.is_empty() {
            return true;
        }
        let mut pages: Vec<_> = placements.iter().map(|p| p.page).collect();
        pages.sort_unstable();
        pages.dedup();
        let mut rows = Vec::new();
        for uid in &unit.uids {
            let mut member_rows = Vec::new();
            for page in &pages {
                let Some(dl) = self.pages.get(page) else { return true; };
                for row in dl.rows_of(*uid) {
                    member_rows.push((row.row, *page, row));
                }
            }
            member_rows.sort_by_key(|(row, _, _)| *row);
            // Only the pending run-in composite admits an intentionally rowless first member.
            if member_rows.is_empty() && unit.captured.kind == "heading" && unit.captured.runin
                && unit.uids.len() == 2 && *uid == unit.uid {
                continue;
            }
            if member_rows.is_empty()
                || member_rows.iter().enumerate().any(|(i, (row, _, _))| *row != i as i64 + 1)
            {
                return true;
            }
            rows.extend(member_rows.into_iter().map(|(_, page, row)| (page, row)));
        }
        if rows.len() != placements.len() { return true; }
        for (i, ((page, captured), live)) in rows.iter().zip(&fast.lines).enumerate() {
            let placement = &placements[i];
            if placement.page != *page || placement.y != captured.y
                || placement.h != captured.h || placement.d != captured.d
                || live.h != captured.h || live.d != captured.d
            {
                return true;
            }
            if i > 0 && rows[i - 1].0 == *page {
                let captured_gap = captured.y.checked_sub(rows[i - 1].1.y);
                let live_gap = live.y.checked_sub(fast.lines[i - 1].y);
                if captured_gap.is_none() || live_gap != captured_gap { return true; }
            }
        }
        false
    }

    /// Probe check: does `fast`, the fast compile of the span's snapshot text, reproduce the
    /// rows the pass shipped for its unit? `Ok` when every row has the same box, glue set and
    /// glyphs (font, char, position, width, expansion); `Err(why)` names the first difference.
    pub fn probe_check(&self, id: ParaId, fast: &DisplayList) -> Result<(), String> {
        let Some(eu) = self.unit(id) else {
            return Err("no layout unit to compare with".into());
        };
        let mut pnos: Vec<i64> = eu.captured.placements.iter().map(|pl| pl.page).collect();
        pnos.sort();
        pnos.dedup();
        let pages: Vec<(i64, &DisplayList)> = pnos
            .iter()
            .filter_map(|p| self.pages.get(p).map(|d| (*p, d)))
            .collect();
        if pages.len() != pnos.len() {
            return Err("page display lists not available".into());
        }
        let (same, total, notes) = compare_unit_rows(fast, &pages, &eu.uids);
        if let Some(n) = notes.first() {
            return Err(n.clone());
        }
        if same != total {
            return Err(format!("{} of {} glyphs differ", total - same, total));
        }
        if total == 0 {
            // an empty box against no rows proves nothing
            return Err("nothing to compare: the unit has no glyph rows".into());
        }
        Ok(())
    }

    /// Units mapped to spans, in document order: (unit, span id).
    pub fn mapped_units(&self) -> Vec<(&EngineUnit, ParaId)> {
        let mut v: Vec<(&EngineUnit, ParaId)> = self
            .units
            .iter()
            .filter_map(|u| u.span.map(|s| (u, s)))
            .collect();
        v.sort_by_key(|(u, _)| u.uid);
        v
    }

    /// Build a store from a capture of `project/main` without a session (verification tools,
    /// tests): the main file and the files it inputs are segmented like the session would, and
    /// the capture installed.
    pub fn offline(
        cap: &CaptureResult,
        project: &std::path::Path,
        main: &str,
        policy: &crate::eligibility::Policy,
    ) -> anyhow::Result<(LayoutStore, crate::document::FileSet)> {
        let texts = crate::document::load_project_files(project, main)?;
        let mut ids = crate::document::IdAllocator(0);
        let mut set = crate::document::FileSet {
            inputted: crate::document::inputted_files(&texts),
            ..Default::default()
        };
        let mut spans = Vec::new();
        // the main file first so its ids come first (tools pick "the middle paragraph" by id)
        for (name, text) in std::iter::once((main, texts[main].as_str())).chain(
            texts
                .iter()
                .filter(|(n, _)| n.as_str() != main)
                .map(|(n, t)| (n.as_str(), t.as_str())),
        ) {
            let fb = crate::document::FileBuf::with_block_envs(
                text,
                &mut ids,
                1,
                policy.theorem_envs.iter().cloned().collect(),
            );
            spans.extend(snapshot_spans_of(
                &fb,
                name,
                policy,
                set.inputted.contains(name),
            ));
            set.files.insert(name.to_string(), fb);
        }
        let mut store = LayoutStore::default();
        store.install(cap, spans, 1)?;
        Ok((store, set))
    }

    /// Page positions for the rows of a unit the layout has no placement for, relative to a
    /// neighbouring unit that has one. `after`: the rows follow the parent's rows, of which the
    /// parent currently shows `parent_rows` (its last fast result; its placement count when
    /// unknown) — exact for consecutive paragraphs with the same baselineskip and no parskip;
    /// otherwise the rows end one baselineskip above the parent's first row. The x is the
    /// parent's left edge (the leftmost of its rows: a display row or a centered line is not
    /// where the text starts). Always approximate.
    pub fn fragments_relative(
        &self,
        parent: ParaId,
        parent_rows: Option<i64>,
        after: bool,
        rows: &[(Sp, Sp)],
    ) -> Option<Vec<Fragment>> {
        let eu = self.unit(parent)?;
        let pl = &eu.captured.placements;
        if pl.is_empty() || rows.is_empty() {
            return None;
        }
        let bs = eu.baselineskip().max(1);
        let (_, fy) = rows[0];
        let left = pl.iter().map(|p| p.x).min().unwrap();
        let (page, ay) = if after {
            let idx = parent_rows.unwrap_or(pl.len() as i64).max(0) as usize;
            if idx < pl.len() {
                (pl[idx].page, pl[idx].y)
            } else {
                let last = pl.last().unwrap();
                (
                    last.page,
                    last.y + (idx as i64 - (pl.len() as i64 - 1)) * bs,
                )
            }
        } else {
            let (_, ly) = rows[rows.len() - 1];
            (pl[0].page, pl[0].y - bs - (ly - fy))
        };
        let ax = left;
        Some(Self::fragments_at(page, ax, ay, rows))
    }

    /// The rows of a unit placed with its first row at (`ax`, `ay`) of `page`, keeping the
    /// box's own geometry: one approximate fragment.
    pub fn fragments_at(page: i64, ax: Sp, ay: Sp, rows: &[(Sp, Sp)]) -> Vec<Fragment> {
        let (fx, fy) = rows[0];
        let xs: Vec<Sp> = rows.iter().map(|(rx, _)| ax + (rx - fx)).collect();
        let baselines: Vec<Sp> = rows.iter().map(|(_, ry)| ay + (ry - fy)).collect();
        vec![Fragment {
            page,
            first_line: 1,
            last_line: rows.len() as i64,
            x: xs[0],
            xs,
            baselines,
            approximate: true,
        }]
    }

    /// Page positions for live rows. Retain stretched spacing while row growth adds no overlap;
    /// boxes that no longer fit keep local geometry, anchored at the page's first placed row.
    /// Rows beyond the cached placements continue on the
    /// last page (`approximate`). Returns None when the unit has no placement; the bool says
    /// whether the pagination is stale (row count differs from the layout).
    pub fn fragments(&self, id: ParaId, rows: &[Line]) -> Option<(Vec<Fragment>, bool)> {
        let eu = self.unit(id)?;
        let placements: &Vec<Placement> = &eu.captured.placements;
        if placements.is_empty() {
            return None;
        }
        let mut stale = rows.len() != placements.len();
        // Match the host's reanchor guard so clearance checks reserve exactly the drawn ink.
        let captured: Option<Vec<_>> = placements.iter().map(|p| {
            let page = self.pages.get(&p.page)?;
            let mut matched = page.lines.iter().filter(|old| old.x == p.x && old.y == p.y);
            match (matched.next(), matched.next()) {
                (Some(old), None) => RowBox::from_row(p.page, p.x, p.y, old),
                _ => None,
            }
        }).collect();
        let live: Option<Vec<_>> = placements.iter().zip(rows)
            .map(|(p, row)| RowBox::from_row(p.page, p.x, p.y, row)).collect();
        let keep_baselines = !stale && captured.zip(live).is_some_and(|(old, live)| {
            live.iter().enumerate().all(|(i, a)| live.iter().enumerate().skip(i + 1).all(|(j, b)| {
                if a.page != b.page { return true; }
                let top = a.top.max(b.top);
                let bottom = a.bottom.min(b.bottom);
                // Check non-adjacent rows too: tall boxes can span several captured baselines.
                top >= bottom || (top >= old[i].top.max(old[j].top)
                    && bottom <= old[i].bottom.min(old[j].bottom))
            }))
        });
        let mut frags = Vec::new();
        let mut i = 0usize; // placement index == fast row index while both exist
        while i < placements.len() && i < rows.len() {
            let page = placements[i].page;
            let anchor = &placements[i];
            let (ax, ay) = (rows[i].x, rows[i].y);
            let first = i;
            let mut xs = Vec::new();
            let mut baselines = Vec::new();
            while i < placements.len() && placements[i].page == page && i < rows.len() {
                let (rx, ry) = (rows[i].x, rows[i].y);
                xs.push(anchor.x + (rx - ax));
                baselines.push(if keep_baselines { placements[i].y } else { anchor.y + (ry - ay) });
                i += 1;
            }
            let last_page_group = i >= placements.len();
            let mut approximate = false;
            if last_page_group {
                while i < rows.len() {
                    let (rx, ry) = (rows[i].x, rows[i].y);
                    xs.push(anchor.x + (rx - ax));
                    baselines.push(anchor.y + (ry - ay));
                    i += 1;
                    approximate = true;
                    stale = true;
                }
            }
            frags.push(Fragment {
                page,
                first_line: first as i64 + 1,
                last_line: i as i64,
                x: xs[0],
                xs,
                baselines,
                approximate,
            });
        }
        Some((frags, stale))
    }
}

/// Compare a fast-path unit display list with the pass's rows for the same unit, which may be
/// spread over several pages. Every row gets its own (x, y) offset from its placement, so the
/// comparison is of each row's content and geometry, not of the vertical arrangement (which the
/// page builder owns). Returns (identical glyphs, compared glyphs, notes on differences).
pub fn compare_unit_rows(
    fast: &DisplayList,
    pages: &[(i64, &DisplayList)],
    uids: &[i64],
) -> (usize, usize, Vec<String>) {
    // rows of every member unit (a composite unit is several capture units), in member order
    let mut keyed: Vec<((usize, i64), i64, &Line)> = Vec::new();
    for (k, uid) in uids.iter().enumerate() {
        for (pno, page) in pages {
            for l in page.rows_of(*uid) {
                keyed.push(((k, l.row), *pno, l));
            }
        }
    }
    keyed.sort_by_key(|(key, _, _)| *key);
    let ref_rows: Vec<(i64, &Line)> = keyed.into_iter().map(|(_, pno, l)| (pno, l)).collect();
    let mut notes = Vec::new();
    if ref_rows.len() != fast.lines.len() {
        notes.push(format!(
            "row count: fast {} vs capture {}",
            fast.lines.len(),
            ref_rows.len()
        ));
    }
    if ref_rows.is_empty() || fast.lines.is_empty() {
        return (0, 0, notes);
    }
    let (mut same, mut total) = (0, 0);
    for (k, (fl, (pno, rl))) in fast.lines.iter().zip(ref_rows.iter()).enumerate() {
        let page: &DisplayList = pages
            .iter()
            .find(|(p, _)| p == pno)
            .map(|(_, d)| *d)
            .unwrap();
        let (ox, oy) = (rl.x - fl.x, rl.y - fl.y);
        // a row holding a cached picture (an image standing in for the drawing the fast path
        // typesets) is judged by its box alone: the glyphs of the picture's labels are inside
        // the image
        let is_cached = |l: &Line| {
            l.items
                .iter()
                .any(|i| matches!(i, Item::Unsupported { kind, .. } if kind == "cached_picture"))
        };
        let cached_row = is_cached(rl) || is_cached(fl);
        if cached_row {
            // the box is what is compared: a matching one counts (a unit made of pictures
            // alone has nothing else to prove itself with)
            total += 1;
            if fl.w == rl.w && fl.h == rl.h && fl.d == rl.d {
                same += 1;
            } else {
                notes.push(format!(
                    "row {} box differs (cached picture): fast ({},{},{}) capture ({},{},{})",
                    k + 1,
                    fl.w,
                    fl.h,
                    fl.d,
                    rl.w,
                    rl.h,
                    rl.d
                ));
            }
            continue;
        }
        if fl.w != rl.w || fl.h != rl.h || fl.d != rl.d || (fl.gs - rl.gs).abs() > 1e-12 {
            notes.push(format!(
                "row {} box/glue differs: fast ({},{},{} gs {}) capture ({},{},{} gs {})",
                k + 1,
                fl.w,
                fl.h,
                fl.d,
                fl.gs,
                rl.w,
                rl.h,
                rl.d,
                rl.gs
            ));
        }
        let fg: Vec<&Item> = fl
            .items
            .iter()
            .filter(|i| matches!(i, Item::Glyph { .. }))
            .collect();
        let rg: Vec<&Item> = rl
            .items
            .iter()
            .filter(|i| matches!(i, Item::Glyph { .. }))
            .collect();
        if fg.len() != rg.len() {
            notes.push(format!(
                "row {} glyph count {} vs {}",
                k + 1,
                fg.len(),
                rg.len()
            ));
        }
        for (a, b) in fg.iter().zip(rg.iter()) {
            total += 1;
            if let (
                Item::Glyph {
                    font: fa,
                    char: ca,
                    index: ia,
                    x: xa,
                    y: ya,
                    width: wa,
                    expansion: ea,
                },
                Item::Glyph {
                    font: fb,
                    char: cb,
                    index: ib,
                    x: xb,
                    y: yb,
                    width: wb,
                    expansion: eb,
                },
            ) = (a, b)
            {
                let font_ok = match (fast.font(*fa), page.font(*fb)) {
                    (Some(da), Some(db)) => da.key() == db.key(),
                    _ => fa == fb,
                };
                if font_ok
                    && ca == cb
                    && ia == ib
                    && xa + ox == *xb
                    && ya + oy == *yb
                    && wa == wb
                    && ea == eb
                {
                    same += 1;
                } else if notes.len() < 6 {
                    notes.push(format!(
                        "row {} glyph differs: fast {:?} capture {:?}",
                        k + 1,
                        a,
                        b
                    ));
                }
            }
        }
        for (kind, pred) in [
            (
                "rule",
                (|i: &&Item| matches!(i, Item::Rule { .. })) as fn(&&Item) -> bool,
            ),
            ("image", |i: &&Item| matches!(i, Item::Image { .. })),
        ] {
            let fr = fl.items.iter().filter(pred).count();
            let rr = rl.items.iter().filter(pred).count();
            if fr != rr {
                notes.push(format!("row {} {kind} count {} vs {}", k + 1, fr, rr));
            }
        }
    }
    (same, total, notes)
}

#[cfg(test)]
mod placement_tests {
    use super::*;


    fn geometry_fixture() -> (LayoutStore, DisplayList) {
        let rows = vec![
            Line { unit: 10, row: 1, y: 100, h: 7, d: 2, w: 50, ..Default::default() },
            Line { unit: 11, row: 1, y: 120, h: 9, d: 3, w: 80, ..Default::default() },
            Line { unit: 11, row: 2, y: 140, h: 7, d: 2, w: 50, ..Default::default() },
        ];
        let placements = rows.iter().enumerate().map(|(i, l)| Placement {
            page: 1, row: i as i64 + 1, y: l.y, h: l.h, d: l.d, w: l.w,
            ..Default::default()
        }).collect();
        let mut store = LayoutStore::default();
        store.by_span.insert(ParaId(7), 0);
        store.units.push(EngineUnit {
            uid: 10, captured: CapturedUnit { uid: 10, rows: 3, placements, ..Default::default() },
            first_para: None, flags: Default::default(), members: vec![], span: Some(ParaId(7)),
            uids: vec![10, 11],
        });
        let dl = DisplayList { lines: rows, ..Default::default() };
        store.pages.insert(1, dl.clone());
        (store, dl)
    }

    #[test]
    fn geometry_ignores_changed_glyphs_width_and_absolute_origin() {
        let (store, mut fast) = geometry_fixture();
        for row in &mut fast.lines {
            row.y += 300;
            row.x += 200;
            row.w += 100;
            row.items.push(Item::Glyph {
                font: 1, char: 88, index: None, x: 0, y: 0, width: 100, expansion: 0,
            });
        }
        assert!(!store.geometry_changed(ParaId(7), &fast));
    }

    #[test]
    fn live_rows_keep_captured_spacing_without_suppressing_full_correction() {
        let (store, mut fast) = geometry_fixture();
        fast.lines[1].y = 112;
        fast.lines[2].y = 124;
        let (fragments, _) = store.fragments(ParaId(7), &fast.lines).unwrap();
        assert_eq!(fragments[0].baselines, vec![100, 120, 140]);
        assert!(store.geometry_changed(ParaId(7), &fast), "raw spacing still requires a full correction");
    }

    #[test]
    fn live_baselines_keep_spacing_when_glyph_growth_fits_between_rows() {
        let (store, mut fast) = geometry_fixture();
        fast.lines[1].y = 112;
        fast.lines[2].y = 124;
        fast.lines[1].h += 1;
        fast.lines[1].d += 2;
        let (fragments, _) = store.fragments(ParaId(7), &fast.lines).unwrap();
        assert_eq!(fragments[0].baselines, vec![100, 120, 140]);
        assert!(store.geometry_changed(ParaId(7), &fast), "changed ink still needs full correction");
    }

    #[test]
    fn combined_row_growth_cannot_overlap_captured_baselines() {
        let (store, mut fast) = geometry_fixture();
        fast.lines[0].d = 11;
        fast.lines[1].h = 10;
        fast.lines[1].y = 123;
        fast.lines[2].y = 145;
        let (fragments, _) = store.fragments(ParaId(7), &fast.lines).unwrap();
        assert_eq!(fragments[0].baselines, vec![100, 123, 145]);
    }

    #[test]
    fn live_baselines_require_complete_unambiguous_matching_boxes_across_pages() {
        for change in ["none", "height", "depth", "count", "missing page", "missing row", "ambiguous row"] {
            let (mut store, mut fast) = geometry_fixture();
            let last = store.pages.get_mut(&1).unwrap().lines.pop().unwrap();
            store.pages.insert(2, DisplayList { lines: vec![last], ..Default::default() });
            store.units[0].captured.placements[2].page = 2;
            fast.lines[1].y = 112;
            fast.lines[1].x = 5;
            fast.lines[2].y = 124;
            match change {
                "height" => fast.lines[1].h = 20,
                "depth" => fast.lines[0].d = 15,
                "count" => fast.lines.push(Line { y: 136, ..fast.lines[2].clone() }),
                "missing page" => { store.pages.remove(&2); },
                "missing row" => store.pages.get_mut(&2).unwrap().lines.clear(),
                "ambiguous row" => { let row = store.pages[&2].lines[0].clone(); store.pages.get_mut(&2).unwrap().lines.push(row); },
                _ => {},
            }
            let (fragments, _) = store.fragments(ParaId(7), &fast.lines).unwrap();
            assert_eq!(fragments[0].baselines, vec![100, if change == "none" { 120 } else { 112 }], "{change}");
            assert_eq!(fragments[0].xs, vec![0, 5], "current horizontal offsets survive");
            assert_eq!(fragments[1].baselines[0], 140);
        }
    }

    #[test]
    fn overlapping_rows_cannot_trade_depth_for_height_across_a_third_row() {
        let (mut store, mut fast) = geometry_fixture();
        store.pages.get_mut(&1).unwrap().lines[1].d = 30;
        store.units[0].captured.placements[1].d = 30;
        store.pages.get_mut(&1).unwrap().lines[2].y = 130;
        store.units[0].captured.placements[2].y = 130;
        fast.lines[1].d = 2;
        fast.lines[1].y = 112;
        fast.lines[2].h = 35;
        fast.lines[2].y = 150;
        let (fragments, _) = store.fragments(ParaId(7), &fast.lines).unwrap();
        assert_eq!(fragments[0].baselines, vec![100, 112, 150]);
    }

    #[test]
    fn geometry_detects_same_count_taller_deeper_and_respaced_member_rows() {
        let (store, fast) = geometry_fixture();
        for field in ["height", "depth", "spacing"] {
            let mut changed = fast.clone();
            match field {
                "height" => changed.lines[1].h += 1,
                "depth" => changed.lines[1].d += 1,
                _ => changed.lines[1].y += 1,
            }
            assert!(store.geometry_changed(ParaId(7), &changed), "{field}");
        }
        let mut changed = fast.clone();
        changed.lines.pop();
        assert!(store.geometry_changed(ParaId(7), &changed));
    }

    #[test]
    fn geometry_compares_spacing_within_each_page_without_a_page_gap() {
        let (mut store, mut fast) = geometry_fixture();
        let mut second = store.pages[&1].clone();
        second.lines.remove(0);
        for line in &mut second.lines { line.y -= 100; }
        store.pages.get_mut(&1).unwrap().lines.truncate(1);
        store.pages.insert(2, second);
        for placement in &mut store.units[0].captured.placements[1..] {
            placement.page = 2;
            placement.y -= 100;
        }
        // The live box is continuous; the captured page-two origin is unrelated to it.
        fast.lines[1].y = 500;
        fast.lines[2].y = 520;
        assert!(!store.geometry_changed(ParaId(7), &fast));
        fast.lines[2].y += 1;
        assert!(store.geometry_changed(ParaId(7), &fast));
    }

    #[test]
    fn geometry_requires_complete_member_rows_pages_and_placements() {
        let (store, fast) = geometry_fixture();
        assert!(store.geometry_changed(ParaId(99), &fast));
        for missing in ["page", "row", "placement", "member", "duplicate", "empty"] {
            let (mut store, fast) = geometry_fixture();
            match missing {
                "page" => { store.pages.clear(); }
                "row" => { store.pages.get_mut(&1).unwrap().lines.pop(); }
                "placement" => { store.units[0].captured.placements.pop(); }
                "member" => { store.units[0].uids.pop(); }
                "duplicate" => { let row = store.pages[&1].lines[1].clone(); store.pages.get_mut(&1).unwrap().lines[2] = row; }
                _ => { store.units[0].captured.placements.clear(); }
            }
            assert!(store.geometry_changed(ParaId(7), &fast), "{missing}");
        }
    }

    fn frag(page: i64, baselines: Vec<Sp>) -> Fragment {
        Fragment {
            page,
            first_line: 1,
            last_line: baselines.len() as i64,
            x: 0,
            xs: baselines.iter().map(|_| 0).collect(),
            baselines,
            approximate: true,
        }
    }

    fn store_with_page(page: i64, height: Sp) -> LayoutStore {
        let mut s = LayoutStore::default();
        let dl = DisplayList {
            page_height: Some(height),
            ..DisplayList::default()
        };
        s.pages.insert(page, dl);
        s
    }

    #[test]
    fn a_placement_off_its_page_is_rejected() {
        let h = 50 * 65536 * 12; // ~12 inch page in sp, order of magnitude only
        let s = store_with_page(1, h);
        // a baseline inside the page is fine
        assert!(s.fragments_on_page(&[frag(1, vec![h / 2])]));
        // a baseline above the page top (the top-of-page overlay bug) is rejected
        assert!(!s.fragments_on_page(&[frag(1, vec![-10])]));
        assert!(!s.fragments_on_page(&[frag(1, vec![0])]));
        // a baseline past the page bottom is rejected
        assert!(!s.fragments_on_page(&[frag(1, vec![h + 10])]));
        // one bad row among good ones rejects the whole placement
        assert!(!s.fragments_on_page(&[frag(1, vec![h / 2, h + 1])]));
        // a page whose height is unknown is not checked (no false drop)
        assert!(s.fragments_on_page(&[frag(9, vec![-100])]));
    }

    const PT: Sp = 65536;

    fn occupied_store() -> (LayoutStore, DisplayList, Vec<Fragment>) {
        let mut store = store_with_page(1, 200 * PT);
        store.pages.get_mut(&1).unwrap().page_width = Some(200 * PT);
        let fast = DisplayList { lines: vec![Line {
            x: 0, y: 0, w: 100 * PT, h: 7 * PT, d: 5 * PT, ..Default::default()
        }], ..Default::default() };
        (store, fast, vec![frag(1, vec![100 * PT])])
    }

    #[test]
    fn placed_rows_maps_each_fragment_row_to_a_checked_page_rectangle() {
        let fast = DisplayList { lines: vec![
            Line { w: 50, h: 7, d: 3, ..Default::default() },
            Line { w: 20, h: 5, d: 2, ..Default::default() },
        ], ..Default::default() };
        let mut first = frag(1, vec![100]);
        first.xs = vec![10];
        let mut second = frag(2, vec![20]);
        second.first_line = 2;
        second.last_line = 2;
        second.xs = vec![30];
        assert_eq!(LayoutStore::placed_rows(&fast, &[first.clone(), second.clone()]), Some(vec![
            RowBox { page: 1, x: 10, right: 60, top: 93, bottom: 103 },
            RowBox { page: 2, x: 30, right: 50, top: 15, bottom: 22 },
        ]));
        assert!(LayoutStore::placed_rows(&fast, &[first.clone()]).is_none(), "unplaced row");
        assert!(LayoutStore::placed_rows(&fast, &[first.clone(), first.clone()]).is_none(), "duplicate row");
        second.xs.clear();
        assert!(LayoutStore::placed_rows(&fast, &[first.clone(), second]).is_none(), "missing x");
        first.first_line = 0;
        assert!(LayoutStore::placed_rows(&fast, &[first]).is_none(), "invalid index");
    }

    #[test]
    fn published_parent_rows_replace_hidden_capture_occupancy_for_a_split() {
        let (mut store, fast, frags) = occupied_store();
        store.pages.get_mut(&1).unwrap().lines.push(Line {
            unit: 99, x: 0, y: 100 * PT, w: 100 * PT, h: 10 * PT, d: 5 * PT, ..Default::default()
        });
        let parent = RowBox { page: 1, x: 0, right: 100 * PT, top: 50 * PT, bottom: 65 * PT };
        assert!(!store.live_rows_fit(ParaId(8), &fast, &frags, &HashSet::new(), &[parent]));
        assert!(store.live_rows_fit(ParaId(8), &fast, &frags, &HashSet::from([99]), &[parent]),
            "the hidden old parent must not block its safe split");
    }

    #[test]
    fn other_live_rows_block_ink_overlap_even_when_capture_is_hidden() {
        let (store, fast, frags) = occupied_store();
        let other = RowBox { page: 1, x: 50 * PT, right: 150 * PT, top: 104 * PT, bottom: 110 * PT };
        assert!(!store.live_rows_fit(ParaId(8), &fast, &frags, &HashSet::from([99]), &[other]));
        for other in [
            RowBox { top: 105 * PT, bottom: 110 * PT, ..other },
            RowBox { x: 100 * PT, right: 150 * PT, ..other },
            RowBox { page: 2, ..other },
        ] {
            assert!(store.live_rows_fit(ParaId(8), &fast, &frags, &HashSet::new(), &[other]));
        }
    }

    #[test]
    fn own_unit_and_deleted_capture_rows_do_not_block_replacement() {
        let (mut store, fast, frags) = occupied_store();
        store.pages.get_mut(&1).unwrap().lines.push(Line {
            unit: 99, x: 0, y: 100 * PT, w: 100 * PT, h: 10 * PT, d: 5 * PT, ..Default::default()
        });
        assert!(!store.live_rows_fit(ParaId(7), &fast, &frags, &HashSet::new(), &[]));
        assert!(store.live_rows_fit(ParaId(7), &fast, &frags, &HashSet::from([99]), &[]), "removed source unit");
        store.by_span.insert(ParaId(7), 0);
        store.units.push(EngineUnit {
            uid: 99, captured: CapturedUnit::default(), first_para: None, flags: Default::default(),
            members: vec![], span: Some(ParaId(7)), uids: vec![99],
        });
        assert!(store.live_rows_fit(ParaId(7), &fast, &frags, &HashSet::new(), &[]), "replace own captured unit");
    }

    #[test]
    fn placed_rows_rejects_missing_or_overflowed_geometry_but_ignores_warm_empty_rows() {
        let (store, mut fast, frags) = occupied_store();
        let mut mismatched = frags.clone();
        mismatched[0].last_line = 2;
        assert!(LayoutStore::placed_rows(&fast, &mismatched).is_none());
        fast.lines[0].w = i64::MAX;
        let mut shifted = frags.clone();
        shifted[0].xs[0] = 10 * PT;
        assert!(LayoutStore::placed_rows(&fast, &shifted).is_none());
        fast.lines[0] = Line::default();
        assert_eq!(LayoutStore::placed_rows(&fast, &frags), Some(vec![]));
        assert!(store.live_rows_fit(ParaId(7), &fast, &[frag(99, vec![100 * PT])], &HashSet::new(), &[]));
    }

    #[test]
    fn live_rows_respect_horizontal_page_edges_and_require_physical_bounds() {
        let (mut store, fast, mut frags) = occupied_store();
        frags[0].xs[0] = 101 * PT;
        assert!(!store.live_rows_fit(ParaId(7), &fast, &frags, &HashSet::new(), &[]));
        frags[0].xs[0] = 100 * PT;
        assert!(store.live_rows_fit(ParaId(7), &fast, &frags, &HashSet::new(), &[]));
        store.pages.get_mut(&1).unwrap().page_width = None;
        assert!(!store.live_rows_fit(ParaId(7), &fast, &frags, &HashSet::new(), &[]));
    }

    #[test]
    fn live_clearance_protects_captured_ink_from_renderer_padding() {
        let (mut store, mut fast, frags) = occupied_store();
        fast.lines[0].d = PT;
        store.pages.get_mut(&1).unwrap().lines.push(Line {
            unit: 99, x: 0, y: 104 * PT, w: 100 * PT, h: 2 * PT, d: PT,
            ..Default::default()
        });
        assert!(!store.live_rows_fit(ParaId(7), &fast, &frags, &HashSet::new(), &[]),
            "ink ends at 101pt but the renderer clears to 103pt across the next row");
        let other = RowBox { page: 1, x: 0, right: 100 * PT, top: 102 * PT, bottom: 105 * PT };
        assert!(store.live_rows_fit(ParaId(7), &fast, &frags, &HashSet::from([99]), &[other]),
            "other live ink is redrawn after all clears");
        store.pages.get_mut(&1).unwrap().lines[0].y = 105 * PT;
        assert!(store.live_rows_fit(ParaId(7), &fast, &frags, &HashSet::new(), &[]),
            "touching the clear band's bottom is safe");
        store.pages.get_mut(&1).unwrap().lines[0] = Line {
            unit: 99, x: 100 * PT + PT / 2, y: 99 * PT, w: 2 * PT, h: PT, d: PT,
            ..Default::default()
        };
        assert!(!store.live_rows_fit(ParaId(7), &fast, &frags, &HashSet::new(), &[]),
            "one-point horizontal padding also clears outside the ink width");
        store.pages.get_mut(&1).unwrap().lines[0] = Line {
            unit: 99, x: 0, y: 91 * PT, w: 100 * PT, h: PT, d: PT + PT / 2,
            ..Default::default()
        };
        assert!(!store.live_rows_fit(ParaId(7), &fast, &frags, &HashSet::new(), &[]),
            "one-point top padding can erase ink above the candidate row");
    }

    #[test]
    fn live_clearance_bridges_row_bands_only_within_each_page() {
        let (mut store, mut fast, _) = occupied_store();
        fast.lines[0].h = 4 * PT;
        fast.lines[0].d = 0;
        fast.lines.push(fast.lines[0].clone());
        store.pages.get_mut(&1).unwrap().lines.push(Line {
            unit: 99, x: 0, y: 111 * PT, w: 100 * PT, h: PT, d: PT,
            ..Default::default()
        });
        assert!(!store.live_rows_fit(ParaId(7), &fast, &[frag(1, vec![100 * PT, 120 * PT])], &HashSet::new(), &[]),
            "the second clear band bridges the whitespace from the prior band");
        fast.lines[1].h = 3 * PT;
        assert!(store.live_rows_fit(ParaId(7), &fast, &[frag(1, vec![100 * PT, 120 * PT])], &HashSet::new(), &[]),
            "baseline gap equal to the four-times threshold does not bridge");
        fast.lines[1].h = 4 * PT;
        store.pages.insert(2, store.pages[&1].clone());
        let mut second = frag(2, vec![120 * PT]);
        second.first_line = 2;
        second.last_line = 2;
        assert!(store.live_rows_fit(ParaId(7), &fast, &[frag(1, vec![100 * PT]), second], &HashSet::new(), &[]),
            "a different page starts its own band sequence");
    }

    #[test]
    fn live_row_growth_requires_clearance_from_page_and_unchanged_neighbors() {
        let mut store = store_with_page(1, 200 * PT);
        store.pages.get_mut(&1).unwrap().page_width = Some(200 * PT);
        store.pages.get_mut(&1).unwrap().lines = vec![Line {
            unit: 99, x: 0, y: 120 * PT, w: 100 * PT, h: 10 * PT, d: 2 * PT, ..Default::default()
        }];
        let mut live = DisplayList { lines: vec![Line {
            x: 0, y: 100 * PT, w: 100 * PT, h: 7 * PT, d: 5 * PT, ..Default::default()
        }], ..Default::default() };
        let placement = vec![frag(1, vec![100 * PT])];
        assert!(store.live_rows_fit(ParaId(7), &live, &placement, &HashSet::new(), &[]));
        live.lines[0].d = 15 * PT;
        assert!(!store.live_rows_fit(ParaId(7), &live, &placement, &HashSet::new(), &[]), "deeper formula overlaps the next paragraph");
        live.lines[0].d = 5 * PT;
        live.lines[0].h = 101 * PT;
        assert!(!store.live_rows_fit(ParaId(7), &live, &placement, &HashSet::new(), &[]), "baseline is inside but top is off the page");
        live.lines[0].h = 7 * PT;
        assert!(!store.live_rows_fit(ParaId(7), &live, &[frag(1, vec![198 * PT])], &HashSet::new(), &[]), "depth extends past page bottom");
        assert!(!store.live_rows_fit(ParaId(7), &live, &[frag(9, vec![100 * PT])], &HashSet::new(), &[]), "missing occupancy cannot prove clearance");
    }
    fn source_dl(anchors: Vec<rtex_dl::SourceAnchor>) -> DisplayList {
        DisplayList {
            lines: vec![Line {
                source_anchors: anchors,
                ..Line::default()
            }],
            ..DisplayList::default()
        }
    }

    fn anchor(file: &str, line: i64) -> rtex_dl::SourceAnchor {
        rtex_dl::SourceAnchor {
            x: 13,
            w: 7,
            file: file.into(),
            line,
            kind: "g".into(),
            start_column: None, end_line: None, end_column: None, y: None,
        }
    }

    #[test]
    fn live_source_origin_is_the_exact_request_not_the_current_span() {
        let mut dl = source_dl(vec![
            anchor("", 2),
            anchor("", 4),
            anchor("", 1),
            anchor("", 6),
        ]);
        normalize_source_anchors(
            &mut dl,
            ["chapter.tex"].into_iter(),
            None,
            Some(("chapter.tex", 91, 3)),
        );
        assert_eq!(
            dl.lines[0].source_anchors,
            vec![anchor("chapter.tex", 91), anchor("chapter.tex", 93)]
        );
    }

    #[test]
    fn math_row_ranges_rebase_both_endpoints_and_reject_invalid_ranges() {
        let mut row = anchor("", 2);
        row.kind = "mr".into();
        row.start_column = Some(3);
        row.end_line = Some(4);
        row.end_column = Some(9);
        row.y = Some(1200);
        let mut missing = row.clone();
        missing.end_column = None;
        let mut backwards = row.clone();
        backwards.end_line = Some(1);
        let mut outside = row.clone();
        outside.end_line = Some(6);
        let mut dl = source_dl(vec![row, missing, backwards, outside]);
        normalize_source_anchors(&mut dl, ["main.tex"].into_iter(), None, Some(("main.tex", 91, 3)));
        assert_eq!(dl.lines[0].source_anchors.len(), 1);
        let row = &dl.lines[0].source_anchors[0];
        assert_eq!((row.line, row.end_line), (91, Some(93)));
        assert_eq!((row.start_column, row.end_column, row.y), (Some(3), Some(9), Some(1200)));
    }

    #[test]
    fn included_source_files_require_an_exact_source_root_for_absolute_paths() {
        let mut dl = source_dl(vec![
            anchor("./chapter.tex", 2),
            anchor("/snapshot/main.tex", 7),
            anchor("/texmf/article.cls", 22),
            anchor("../outside.tex", 3),
            anchor("/outside/chapter.tex", 5),
            anchor("/snapshot/a/main.tex", 6),
        ]);
        normalize_source_anchors(
            &mut dl,
            ["chapter.tex", "main.tex", "a/main.tex"].into_iter(),
            Some(std::path::Path::new("/snapshot")),
            None,
        );
        // An outside file with the same basename must not become a project location.
        assert_eq!(
            dl.lines[0].source_anchors,
            vec![
                anchor("chapter.tex", 2),
                anchor("main.tex", 7),
                anchor("a/main.tex", 6)
            ]
        );
    }

    #[test]
    fn source_metadata_is_not_a_layout_fidelity_difference() {
        let glyph = Item::Glyph {
            font: 1,
            char: 65,
            index: None,
            x: 0,
            y: 0,
            width: 50,
            expansion: 0,
        };
        let mut page = source_dl(vec![anchor("main.tex", 91)]);
        page.lines[0].unit = 3;
        page.lines[0].row = 1;
        page.lines[0].items = vec![glyph];
        let mut live = page.clone();
        live.source_revision = Some(17);
        live.lines[0].source_anchors = vec![anchor("main.tex", 200)];
        let (same, total, notes) = compare_unit_rows(&live, &[(1, &page)], &[3]);
        assert_eq!((same, total), (1, 1));
        assert!(notes.is_empty(), "{notes:?}");
    }
    #[test]
    fn anchor_changes_are_delivered_but_revision_alone_does_not_redraw_pages() {
        let dir = std::env::temp_dir().join(format!(
            "rtex-source-layout-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cap = CaptureResult {
            out_dir: dir.clone(),
            jobname: "main".into(),
            json: crate::capture::CaptureJson {
                pages: 1,
                ..Default::default()
            },
            pdf: dir.join("main.pdf"),
            log: dir.join("main.log"),
            wall: std::time::Duration::ZERO,
            exit_ok: true,
        };
        let snapshot = || {
            vec![SnapshotSpan {
                id: ParaId(1),
                file: "main.tex".into(),
                first_line: 1,
                last_line: 200,
                last_revision: 1,
                background_only: false,
                unfinished: false,
                text: String::new(),
            }]
        };
        let page_path = dir.join("main.rtex-page1.json");
        let mut page = source_dl(vec![anchor("main.tex", 91)]);
        page.source_revision = Some(999); // capture-supplied revision is never trusted
        std::fs::write(&page_path, serde_json::to_vec(&page).unwrap()).unwrap();
        let mut store = LayoutStore::default();
        assert_eq!(store.install(&cap, snapshot(), 1).unwrap(), vec![1]);
        let h = store.page_hashes[&1];
        assert_eq!(store.pages[&1].source_revision, Some(1));
        assert!(store.install(&cap, snapshot(), 3).unwrap().is_empty());
        assert_eq!(store.page_hashes[&1], h);
        assert_eq!(store.pages[&1].source_revision, Some(3));
        page.lines[0].source_anchors[0].line = 92;
        std::fs::write(&page_path, serde_json::to_vec(&page).unwrap()).unwrap();
        assert_eq!(store.install(&cap, snapshot(), 4).unwrap(), vec![1]);
        assert_ne!(store.page_hashes[&1], h);
        assert_eq!(store.pages[&1].source_revision, Some(4));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unsettled_spans_come_from_unfinished_structures_and_error_lines() {
        let span = |id: u64, file: &str, first: i64, last: i64, unfinished: bool| SnapshotSpan {
            id: ParaId(id),
            file: file.into(),
            first_line: first,
            last_line: last,
            last_revision: 1,
            background_only: unfinished,
            unfinished,
            text: String::new(),
        };
        let mut store = LayoutStore {
            snapshot_spans: vec![
                span(1, "main.tex", 1, 5, false),
                span(2, "main.tex", 7, 9, false),
                span(3, "main.tex", 11, 12, true),
                span(4, "chapters/main.tex", 1, 3, false),
            ],
            ..Default::default()
        };
        // a missing `$` reported at the blank line after paragraph 2, an error in the chapter
        store.mark_unsettled(
            [(Some("./main.tex"), Some(10)), (Some("src-body-0/chapters/main.tex"), Some(2))].into_iter(),
        );
        let mut ids: Vec<u64> = store.unsettled.iter().map(|id| id.0).collect();
        ids.sort();
        assert_eq!(ids, vec![2, 3, 4]);
        assert!(!store.unsettled_any);
        // an error without a line in a known span may belong anywhere
        store.mark_unsettled([(None, None)].into_iter());
        assert!(store.unsettled_any);
        assert!(store.unsettled.contains(&ParaId(3)) && store.unsettled.len() == 1);
        store.mark_unsettled([(Some("other.tex"), Some(4))].into_iter());
        assert!(store.unsettled_any);
    }

    #[test]
    fn snapshots_record_incomplete_math_for_probe_and_recovery() {
        use crate::document::{FileBuf, IdAllocator};
        let policy = crate::eligibility::Policy::default();
        for (math, unfinished) in [
            (r"$\left( a$", true),
            (r"$\frac{a}$", true),
            ("$x_$", true),
            (r"$\left( a\right)$", false),
            (r"$\frac12$", false),
            ("$x_2$", false),
        ] {
            let source = format!("\\documentclass{{article}}\n\\begin{{document}}\nTarget {math}.\n\nUnaffected.\n\\end{{document}}\n");
            let fb = FileBuf::new(&source, &mut IdAllocator(0), 1);
            let spans = snapshot_spans_of(&fb, "main.tex", &policy, false);
            let target = spans.iter().find(|s| s.text.contains("Target")).unwrap();
            assert_eq!(target.unfinished, unfinished, "{math}");
            let other = spans.iter().find(|s| s.text.contains("Unaffected")).unwrap();
            assert!(!other.unfinished, "{math} affected the following paragraph");
        }
    }

    fn install_composite_capture(json: serde_json::Value) -> (LayoutStore, ParaId) {
        install_composite_source(json, "\\documentclass{article}\n\\begin{document}\n\\subsection{Title} Prose.\n\n\\end{document}\n")
    }

    fn install_composite_source(json: serde_json::Value, source: &str) -> (LayoutStore, ParaId) {
        let fb = crate::document::FileBuf::new(source, &mut crate::document::IdAllocator(0), 1);
        let snapshot = snapshot_spans_of(&fb, "main.tex", &crate::eligibility::Policy::default(), false);
        let id = snapshot.iter().find(|s| s.text.contains("Title")).unwrap().id;
        let cap = CaptureResult {
            out_dir: std::env::temp_dir().join("rtex-composite-layout-no-files"),
            jobname: "main".into(),
            json: serde_json::from_value(json).unwrap(),
            pdf: Default::default(),
            log: Default::default(),
            wall: std::time::Duration::ZERO,
            exit_ok: true,
        };
        let mut store = LayoutStore::default();
        store.install(&cap, snapshot, 1).unwrap();
        (store, id)
    }

    #[test]
    fn capture_boundary_learned_run_in_block_has_live_snapshot_status() {
        for name in ["paragraph", "subparagraph"] {
            let source = format!("\\{name}{{Title}}\n\\begin{{proof}}\nBLOCKCONTROL holds.\n\\end{{proof}}\n");
            let mut ids = crate::document::IdAllocator(0);
            let mut fb = crate::document::FileBuf::new(&source, &mut ids, 1);
            let policy = crate::eligibility::Policy::default();
            assert!(snapshot_spans_of(&fb, "main.tex", &policy, false)[0].background_only);
            fb.learn_run_in_headings(&[name.into()], &mut ids, 1);
            let snapshot = snapshot_spans_of(&fb, "main.tex", &policy, false);
            assert_eq!(snapshot.len(), 1);
            assert!(!snapshot[0].background_only, "{name}: learned composite must get a live marker");
        }
    }

    #[test]
    fn capture_boundary_pending_run_in_heading_and_block_keep_the_pre_heading_context() {
        let capture = serde_json::json!({
            "version": 1, "jobname": "main", "pages": 0,
            "units": [
                {"uid": 10, "kind": "heading", "name": "subsection", "runin": true, "nest": 0,
                 "begin_line": 3, "end_line": 3, "ints": {"hangafter": 1},
                 "advanced": {"subsection": 1}},
                {"uid": 11, "kind": "env", "name": "theorem", "nest": 0,
                 "begin_line": 3, "end_line": 5, "seqs": [1], "rows": 1,
                 "everypar": "pending heading", "advanced": {"theorem": 1},
                 "placements": [{"page": 1, "row": 1, "x": 10, "y": 20, "w": 50, "h": 5, "d": 0}]}
            ],
            "paragraphs": [{"seq": 1, "groupcode": "", "nest": 1, "end_line": 5,
                "flags": {"glyphs": 1}}]
        });
        let source = "\\documentclass{article}\n\\begin{document}\n\\subsection{Title}\\begin{theorem}\nBLOCKCONTROL\n\\end{theorem}\n\n\\end{document}\n";
        let (mut store, id) = install_composite_source(capture.clone(), source);
        let unit = store.unit(id).expect("a pending heading and its block must replay together");
        assert_eq!(unit.kind(), "heading");
        assert_eq!(unit.uids, vec![10, 11]);
        assert_eq!(unit.rows(), 1);
        assert_eq!(unit.captured.everypar, "");
        assert_eq!(unit.context_json()["ints"]["hangafter"], 1);
        assert_eq!(unit.advanced(), BTreeMap::from([("subsection".into(), 1), ("theorem".into(), 1)]));
        assert_eq!(store.mapped_units().len(), 1);
        let placement = store.unit(id).unwrap().captured.placements[0].clone();
        let fast = DisplayList { lines: vec![Line {
            unit: 11, row: 1, x: placement.x, y: placement.y,
            w: placement.w, h: placement.h, d: placement.d, ..Default::default()
        }], ..Default::default() };
        store.pages.insert(1, fast.clone());
        assert!(!store.geometry_changed(id, &fast), "an empty pending heading does not change row geometry");
        store.pages.get_mut(&1).unwrap().lines.clear();
        assert!(store.geometry_changed(id, &fast), "missing block rows still require correction");
        for (index, field, value) in [
            (0, "runin", serde_json::json!(false)),
            (0, "placements", serde_json::json!([{"page": 1, "row": 1, "x": 10, "y": 10, "w": 50, "h": 5, "d": 0}])),
            (1, "name", serde_json::json!("figure")),
            (1, "nest", serde_json::json!(1)),
            (1, "end_line", serde_json::json!(99)),
            (1, "placements", serde_json::json!([])),
        ] {
            let mut unsafe_capture = capture.clone();
            unsafe_capture["units"][index][field] = value;
            let (store, id) = install_composite_source(unsafe_capture, source);
            assert!(store.unit(id).is_none(), "unsafe composite: unit {index}, {field}");
        }
    }

    #[test]
    fn same_line_heading_and_prose_keep_one_context_and_all_rows() {
        let (mut store, id) = install_composite_capture(serde_json::json!({
            "version": 1, "jobname": "main", "pages": 0,
            "units": [
                {"uid": 10, "kind": "heading", "name": "subsection", "nest": 0,
                 "begin_line": 3, "end_line": 3, "seqs": [1], "rows": 1,
                 "ints": {"hangafter": 1}, "nfss": {"series": "m"},
                 "advanced": {"subsection": 1},
                 "placements": [{"page": 1, "row": 1, "x": 10, "y": 20, "w": 50, "h": 5, "d": 0}]},
                {"uid": 11, "kind": "par", "nest": 1,
                 "begin_line": 3, "end_line": 4, "seqs": [2], "rows": 1,
                 "advanced": {"equation": 2},
                 "placements": [{"page": 1, "row": 1, "x": 10, "y": 40, "w": 50, "h": 5, "d": 0}]}
            ],
            "paragraphs": [
                {"seq": 1, "groupcode": "", "nest": 1, "end_line": 3,
                 "begin": {"line": 3, "nest": 1, "nfss": {"series": "bx"}},
                 "flags": {"glyphs": 1}},
                {"seq": 2, "groupcode": "", "nest": 1, "end_line": 4,
                 "flags": {"glyphs": 1, "dir": 1}}
            ]
        }));
        let unit = store.unit(id).expect("same-line heading and prose must share a live unit");
        assert_eq!(unit.kind(), "heading");
        assert_eq!(unit.uids, vec![10, 11]);
        assert_eq!(unit.rows(), 2);
        assert_eq!(unit.captured.seqs, vec![1, 2]);
        assert_eq!(unit.captured.end_line, Some(4));
        assert_eq!(unit.members, vec![(String::new(), 1), (String::new(), 1)]);
        assert_eq!(unit.flags["glyphs"], 2);
        assert_eq!(unit.flags["dir"], 1);
        assert!(crate::eligibility::check_engine_unit(
            unit.kind(), "", unit.has_context(), unit.rows(), &unit.flags, None,
        ).contains(&crate::eligibility::Reason::EngineFlag("dir=1".into())));
        assert_eq!(unit.advanced(), BTreeMap::from([("subsection".into(), 1), ("equation".into(), 2)]));
        assert_eq!(unit.context_json()["ints"]["hangafter"], 1);
        assert_eq!(unit.context_json()["begin"]["nfss"]["series"], "m");
        assert_eq!(unit.captured.placements.iter().map(|p| p.row).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(store.mapped_units().len(), 1);
        let page = DisplayList {
            lines: unit.captured.placements.iter().zip(&unit.uids).map(|(p, uid)| Line {
                unit: *uid, row: 1, x: p.x, y: p.y, w: p.w, h: p.h, d: p.d,
                items: vec![Item::Glyph {
                    font: 1, char: *uid, index: None, x: p.x, y: p.y, width: 50, expansion: 0,
                }],
                ..Default::default()
            }).collect(),
            ..Default::default()
        };
        let mut fast = page.clone();
        store.pages.insert(1, page);
        assert!(store.probe_check(id, &fast).is_ok());
        fast.lines[1].items.clear();
        assert!(store.probe_check(id, &fast).is_err(), "prose rows must participate in fidelity checks");
        store.mark_unsettled([(Some("main.tex"), Some(3))].into_iter());
        assert!(store.unsettled.contains(&id));
    }

    #[test]
    fn a_composite_cannot_claim_another_source_spans_paragraph() {
        let (store, id) = install_composite_source(serde_json::json!({
            "version": 1, "jobname": "main", "pages": 0,
            "units": [
                {"uid": 10, "kind": "heading", "name": "subsection", "nest": 0,
                 "begin_line": 1, "end_line": 1},
                {"uid": 11, "kind": "par", "nest": 1, "begin_line": 1, "end_line": 2}
            ]
        }), "\\subsection{Title}\nDistinct source span.\n\n");
        assert!(store.unit(id).is_none(), "a captured paragraph overlaps a different source span");
    }

    #[test]
    fn unsafe_heading_composites_remain_ambiguous() {
        let heading = serde_json::json!({
            "uid": 10, "kind": "heading", "name": "subsection", "nest": 0, "begin_line": 3
        });
        let paragraph = serde_json::json!({
            "uid": 11, "kind": "par", "nest": 1, "begin_line": 3
        });
        let changed = |base: &serde_json::Value, key: &str, value: serde_json::Value| {
            let mut unit = base.clone();
            unit[key] = value;
            unit
        };
        for units in [
            vec![changed(&heading, "runin", true.into()), paragraph.clone()],
            vec![heading.clone(), changed(&paragraph, "kind", "env".into())],
            vec![heading.clone(), changed(&paragraph, "nest", 2.into())],
            vec![heading.clone(), heading.clone()],
            vec![paragraph.clone(), heading.clone()],
            vec![heading.clone(), serde_json::json!({"uid": 99, "kind": "par", "nest": 1, "begin_line": 3, "file": "other.tex"}), paragraph.clone()],
        ] {
            let (store, id) = install_composite_capture(serde_json::json!({
                "version": 1, "jobname": "main", "pages": 0, "units": units
            }));
            assert!(store.unit(id).is_none(), "unsafe composite: {:?}", store.units);
        }
    }

}
