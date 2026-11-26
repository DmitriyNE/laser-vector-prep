//! Format-independent result of reading an input file, and the front door that detects a
//! file's format and dispatches to the right reader.
//!
//! Every reader produces the same thing: named layers of primitives in millimetres, plus
//! diagnostics. Readers never execute anything from the file and never fetch anything.

use serde::{Deserialize, Serialize};

use crate::affine::{self, Affine};
use crate::diag::Diagnostic;
use crate::dxf;
use crate::model::SourceFormat;
use crate::pline::Pline;
use crate::region::LoopRule;
use crate::units::Unit;

#[derive(Clone, Debug)]
pub struct ReadOptions {
    /// Chordal tolerance for flattening curves the model cannot hold exactly (ellipses,
    /// splines, Béziers, non-uniformly scaled arcs).
    pub tolerance_mm: f64,
    /// Units applied when the file declares none.
    pub assume_units: Unit,
    /// Units of the file's coordinates, overriding what it declares. Honoured by the
    /// readers whose files may declare none or the wrong ones ([`units_settable`]).
    pub units: Option<Unit>,
    /// Scale, mirror and rotation applied to everything read.
    pub placement: Placement,
    /// Work limit for one import, in [`Budget`] units.
    pub max_work: u64,
}

impl Default for ReadOptions {
    fn default() -> Self {
        Self {
            tolerance_mm: DEFAULT_TOLERANCE_MM,
            assume_units: Unit::Millimetre,
            units: None,
            placement: Placement::default(),
            max_work: MAX_IMPORT_WORK,
        }
    }
}

/// Chord tolerance of curves flattened at import (1 µm).
pub const DEFAULT_TOLERANCE_MM: f64 = 0.001;

/// Whether a format's units can be set at import: DXF (`$INSUNITS` missing, or wrong when a
/// drawing was made on another unit's template), Gerber (`MO` missing in old files) and SVG
/// (a root size without units is CSS pixels, which other programs write at 72 per inch).
/// PDF points, GDSII database units and IPC-2581 units are exact.
pub fn units_settable(format: SourceFormat) -> bool {
    matches!(
        format,
        SourceFormat::Dxf | SourceFormat::Gerber | SourceFormat::Svg
    )
}

/// What an import does to a file's geometry after reading it, about the file's origin:
/// scale, then mirror, then rotate counter-clockwise in quarter turns. Every step is a
/// similarity, so arcs stay exact; stroke widths scale with the drawing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Placement {
    pub scale: f64,
    /// Negate x (mirror left to right).
    pub flip_x: bool,
    /// Negate y (mirror top to bottom).
    pub flip_y: bool,
    /// Counter-clockwise quarter turns, 0 to 3.
    pub quarter_turns: u8,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            scale: 1.0,
            flip_x: false,
            flip_y: false,
            quarter_turns: 0,
        }
    }
}

impl Placement {
    pub fn affine(&self) -> Affine {
        let sx = if self.flip_x { -self.scale } else { self.scale };
        let sy = if self.flip_y { -self.scale } else { self.scale };
        Affine::scale(sx, sy).then(&Affine::quarter_turns(self.quarter_turns))
    }

    pub fn is_identity(&self) -> bool {
        self.affine().is_identity()
    }

    /// How the placement reads in a diagnostic: "scaled ×2, mirrored in x, rotated 90°".
    fn describe(&self) -> String {
        let mut parts = Vec::new();
        if self.scale != 1.0 {
            parts.push(format!("scaled ×{}", self.scale));
        }
        match (self.flip_x, self.flip_y) {
            (true, true) => parts.push("mirrored in x and y".to_string()),
            (true, false) => parts.push("mirrored in x".to_string()),
            (false, true) => parts.push("mirrored in y".to_string()),
            (false, false) => {}
        }
        if self.quarter_turns % 4 != 0 {
            parts.push(format!(
                "rotated {}°",
                90 * u32::from(self.quarter_turns % 4)
            ));
        }
        parts.join(", ")
    }
}

/// Smallest and largest import scale: a millionth to a million.
pub const SCALE_RANGE: (f64, f64) = (1e-6, 1e6);

/// Finest and coarsest curve tolerance an import accepts (0.1 µm to 1 mm).
pub const TOLERANCE_RANGE_MM: (f64, f64) = (1e-4, 1.0);

/// How the host asks for a file to be read: its units, placement and curve tolerance. Kept
/// with the file for the session and echoed in its summary; never part of a profile.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImportSettings {
    /// Units of the file's coordinates; absent uses what the file declares (or the assumed
    /// millimetres). Ignored for formats whose units are exact ([`units_settable`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub units: Option<Unit>,
    #[serde(flatten)]
    pub placement: Placement,
    pub tolerance_mm: f64,
}

impl Default for ImportSettings {
    fn default() -> Self {
        Self {
            units: None,
            placement: Placement::default(),
            tolerance_mm: DEFAULT_TOLERANCE_MM,
        }
    }
}

impl ImportSettings {
    /// The read options these settings make, or why they are out of range.
    pub fn read_options(&self) -> Result<ReadOptions, String> {
        let s = self.placement.scale;
        if !(s.is_finite() && (SCALE_RANGE.0..=SCALE_RANGE.1).contains(&s)) {
            return Err(format!(
                "import scale {s} is outside {} to {}",
                SCALE_RANGE.0, SCALE_RANGE.1
            ));
        }
        let t = self.tolerance_mm;
        if !(t.is_finite() && (TOLERANCE_RANGE_MM.0..=TOLERANCE_RANGE_MM.1).contains(&t)) {
            return Err(format!(
                "curve tolerance {t} mm is outside {} to {} mm",
                TOLERANCE_RANGE_MM.0, TOLERANCE_RANGE_MM.1
            ));
        }
        Ok(ReadOptions {
            tolerance_mm: t,
            units: self.units,
            placement: Placement {
                quarter_turns: self.placement.quarter_turns % 4,
                ..self.placement
            },
            ..ReadOptions::default()
        })
    }
}

/// Message of an import stopped by the host.
pub const CANCELLED: &str = "import cancelled";

/// Default work limit of one import. A unit is roughly 24 bytes of geometry (one vertex);
/// ten million is about 240 MB, a quarter of the 1 GiB the browser's geometry worker can
/// address, leaving room for the evaluation that copies it.
pub const MAX_IMPORT_WORK: u64 = 10_000_000;

/// Work counter for one import. Readers charge every vertex they emit (including each copy
/// made by block references, arrays, step-and-repeat and form XObjects), a primitive's
/// allocation overhead, and each instance or operator they interpret, so a small file that
/// expands exponentially is refused instead of exhausting memory or time. It is also where
/// an import notices that the host cancelled it ([`crate::cancel`]).
#[derive(Debug)]
pub struct Budget {
    left: u64,
    exhausted: bool,
    cancelled: bool,
    since_check: u64,
}

impl Budget {
    /// Allocation overhead of one primitive, in units.
    pub const PRIMITIVE: u64 = 6;

    /// Units between checks for cancellation.
    const CHECK_EVERY: u64 = 1 << 16;

    pub fn new(limit: u64) -> Self {
        Self {
            left: limit,
            exhausted: false,
            cancelled: false,
            since_check: 0,
        }
    }

    /// Charge `n` units. Returns false once the budget is spent (or the import was
    /// cancelled), and keeps returning false.
    pub fn spend(&mut self, n: u64) -> bool {
        if self.exhausted {
            return false;
        }
        self.since_check += n;
        if self.since_check >= Self::CHECK_EVERY {
            self.since_check = 0;
            if crate::cancel::cancelled() {
                self.cancelled = true;
                self.exhausted = true;
                return false;
            }
        }
        match self.left.checked_sub(n) {
            Some(left) => {
                self.left = left;
                true
            }
            None => {
                self.left = 0;
                self.exhausted = true;
                false
            }
        }
    }

    /// Charge one primitive with `vertices` vertices.
    pub fn primitive(&mut self, vertices: usize) -> bool {
        self.spend(Self::PRIMITIVE + vertices as u64)
    }

    /// Charge a region boolean over `vertices` input vertices (clipping a fill, combining
    /// clip paths). A boolean costs far more time per vertex than copying geometry.
    pub fn boolean(&mut self, vertices: usize) -> bool {
        self.spend(100 + 10 * vertices as u64)
    }

    pub fn exhausted(&self) -> bool {
        self.exhausted
    }

    /// The import error for a file that ran out of budget (or whose import was cancelled).
    pub fn error(&self, format: SourceFormat) -> ReadError {
        if self.cancelled {
            return ReadError {
                format: Some(format),
                message: CANCELLED.into(),
            };
        }
        ReadError {
            format: Some(format),
            message: "the file expands to more geometry than the browser can hold (nested blocks, arrays, repeats or forms multiply it past about 10 million vertices); import refused".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Primitive {
    /// Open or closed centreline. `width` is a constant stroke width in mm when the source
    /// carried one (polyline widths, Gerber draws, GDSII paths); `None` is a zero-width
    /// centreline.
    Path { pline: Pline, width: Option<f64> },
    /// Filled area bounded by loops (hatches, flashes, regions, polygons).
    Hatch {
        loops: Vec<Pline>,
        rule: LoopRule,
        solid: bool,
        pattern: String,
    },
}

#[derive(Clone, Debug, Default)]
pub struct SourceLayer {
    pub name: String,
    /// AutoCAD Color Index from a DXF layer table, if declared.
    pub color: Option<i16>,
    /// What the layer is, when the format says so (Gerber X2 `TF.FileFunction` such as
    /// `Copper,L1,Top`, IPC-2581 `layerFunction`). Matched by `MatchRule::Function`.
    pub function: Option<String>,
    pub primitives: Vec<Primitive>,
}

#[derive(Clone, Debug)]
pub struct SourceDocument {
    pub format: SourceFormat,
    /// Format version string when the file states one (DXF `$ACADVER`, PDF header…).
    pub version: Option<String>,
    /// Declared units; `None` when the file was unitless and `ReadOptions::assume_units`
    /// applied. Coordinates are always millimetres.
    pub units: Option<Unit>,
    /// Sorted by name. May include declared-but-empty layers.
    pub layers: Vec<SourceLayer>,
    pub diagnostics: Vec<Diagnostic>,
}

impl SourceDocument {
    pub fn layer(&self, name: &str) -> Option<&SourceLayer> {
        self.layers.iter().find(|l| l.name == name)
    }
}

/// A file could not be read at all. Partial problems are diagnostics on the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadError {
    pub format: Option<SourceFormat>,
    pub message: String,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.format {
            Some(fm) => write!(f, "{}: {}", format_name(fm), self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for ReadError {}

pub fn format_name(f: SourceFormat) -> &'static str {
    match f {
        SourceFormat::Dxf => "DXF",
        SourceFormat::Gerber => "Gerber",
        SourceFormat::Svg => "SVG",
        SourceFormat::Pdf => "PDF",
        SourceFormat::Gds => "GDSII",
        SourceFormat::Ipc2581 => "IPC-2581",
    }
}

/// Extensions commonly used for each format, lower case, without the dot.
pub fn extensions(f: SourceFormat) -> &'static [&'static str] {
    match f {
        SourceFormat::Dxf => &["dxf"],
        SourceFormat::Gerber => &[
            "gbr", "ger", "gtl", "gbl", "gts", "gbs", "gto", "gbo", "gtp", "gbp", "gko", "gml",
            "gm1", "gm2", "gm3", "g1", "g2", "g3", "g4", "g5", "g6", "gp1", "gp2", "gpt", "gpb",
            "pho", "art",
        ],
        SourceFormat::Svg => &["svg"],
        SourceFormat::Pdf => &["pdf"],
        SourceFormat::Gds => &["gds", "gds2", "gdsii", "sf"],
        SourceFormat::Ipc2581 => &["xml", "cvg"],
    }
}

/// Every extension the app accepts, for file pickers.
pub fn all_extensions() -> Vec<&'static str> {
    [
        SourceFormat::Dxf,
        SourceFormat::Gerber,
        SourceFormat::Svg,
        SourceFormat::Pdf,
        SourceFormat::Gds,
        SourceFormat::Ipc2581,
    ]
    .into_iter()
    .flat_map(|f| extensions(f).iter().copied())
    .collect()
}

fn extension_of(name: &str) -> Option<String> {
    let dot = name.rfind('.')?;
    Some(name[dot + 1..].to_ascii_lowercase())
}

/// Decide a file's format from its content first and its extension second. Content wins
/// because extensions lie (`.xml` may be anything, `.gm1` is a convention).
pub fn detect_format(name: &str, bytes: &[u8]) -> Option<SourceFormat> {
    let head: &[u8] = &bytes[..bytes.len().min(4096)];
    let text = String::from_utf8_lossy(head);
    let trimmed = text.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
    if trimmed.starts_with("%PDF-") {
        return Some(SourceFormat::Pdf);
    }
    if bytes.len() >= 6 && bytes[0] == 0 && bytes[1] == 6 && bytes[2] == 0 && bytes[3] == 2 {
        // HEADER record: length 6, type 0x00, data type 0x02.
        return Some(SourceFormat::Gds);
    }
    if trimmed.starts_with("<?xml") || trimmed.starts_with('<') {
        if text.contains("<IPC-2581") {
            return Some(SourceFormat::Ipc2581);
        }
        if text.contains("<svg") {
            return Some(SourceFormat::Svg);
        }
    }
    if trimmed.starts_with("AutoCAD Binary DXF") {
        return Some(SourceFormat::Dxf);
    }
    let gerber_marks = ["%FS", "%MO", "%AD", "%TF", "%LP", "G04", "%AM", "%SR"];
    if gerber_marks.iter().any(|m| text.contains(m)) && !text.contains("SECTION") {
        return Some(SourceFormat::Gerber);
    }
    let looks_like_dxf =
        text.contains("SECTION") || trimmed.starts_with("999") || trimmed.starts_with('0');
    if looks_like_dxf && (text.contains("SECTION") || extension_of(name).as_deref() == Some("dxf"))
    {
        return Some(SourceFormat::Dxf);
    }
    let ext = extension_of(name)?;
    [
        SourceFormat::Dxf,
        SourceFormat::Gerber,
        SourceFormat::Svg,
        SourceFormat::Pdf,
        SourceFormat::Gds,
        SourceFormat::Ipc2581,
    ]
    .into_iter()
    .find(|f| extensions(*f).contains(&ext.as_str()))
}

/// Read any supported file. `name` is used for format detection and for diagnostics only.
pub fn read_any(name: &str, bytes: &[u8], opts: &ReadOptions) -> Result<SourceDocument, ReadError> {
    let Some(format) = detect_format(name, bytes) else {
        return Err(ReadError {
            format: None,
            message: format!(
                "{name}: unrecognised file format (supported: DXF, Gerber RS-274X, SVG, PDF, GDSII, IPC-2581)"
            ),
        });
    };
    read_as(format, name, bytes, opts)
}

/// Coordinates further than this from the origin (1 km) are no drawing a galvo marks; the
/// file is corrupt or mis-scaled. Such primitives are dropped at import so no later stage
/// (booleans, offsets, ordering rasters, the `f32` preview) ever sees them.
pub const MAX_COORDINATE_MM: f64 = 1e6;

/// Read a file with the reader for `format`, without detection.
pub fn read_as(
    format: SourceFormat,
    name: &str,
    bytes: &[u8],
    opts: &ReadOptions,
) -> Result<SourceDocument, ReadError> {
    let mut doc = read_unchecked(format, name, bytes, opts)?;
    // Geometry steps inside a reader stop early when cancelled; never keep what they left.
    if crate::cancel::cancelled() {
        return Err(ReadError {
            format: Some(format),
            message: CANCELLED.into(),
        });
    }
    if opts.units.is_some() && !units_settable(format) {
        doc.diagnostics.push(Diagnostic::warning(
            "source.units_fixed",
            format!(
                "{} units are exact and cannot be set; use the import scale instead",
                format_name(format)
            ),
        ));
    }
    place(&mut doc, &opts.placement);
    drop_out_of_range(&mut doc);
    Ok(doc)
}

/// Apply an import's placement to everything read, before the range check (a placement
/// may bring a mis-scaled file into range, or take one out of it).
fn place(doc: &mut SourceDocument, placement: &Placement) {
    let xf = placement.affine();
    if xf.is_identity() {
        return;
    }
    let factor = xf.scale_factor();
    for layer in &mut doc.layers {
        for prim in &mut layer.primitives {
            match prim {
                Primitive::Path { pline, width } => {
                    // A similarity: arcs stay exact and the tolerance is never used.
                    *pline = affine::transform_pline(pline, &xf, DEFAULT_TOLERANCE_MM);
                    *width = width.map(|w| w * factor);
                }
                Primitive::Hatch { loops, .. } => {
                    for l in loops.iter_mut() {
                        *l = affine::transform_pline(l, &xf, DEFAULT_TOLERANCE_MM);
                    }
                }
            }
        }
    }
    doc.diagnostics.push(Diagnostic::info(
        "source.placement",
        format!("placed {} about the file's origin", placement.describe()),
    ));
}

/// Whether every vertex of `p` is finite and within [`MAX_COORDINATE_MM`] of the origin.
pub(crate) fn in_range(p: &Pline) -> bool {
    p.vertex_data.iter().all(|v| {
        v.x.abs() <= MAX_COORDINATE_MM && v.y.abs() <= MAX_COORDINATE_MM && v.bulge.is_finite()
    })
}

/// Whether a stroke width is one a drawing can have.
pub(crate) fn width_in_range(w: f64) -> bool {
    (0.0..=MAX_COORDINATE_MM).contains(&w)
}

/// The error for `dropped` primitives of `layer` left out by the range check.
pub(crate) fn out_of_range(dropped: usize, layer: &str) -> Diagnostic {
    Diagnostic::error(
        "source.out_of_range",
        format!(
            "{dropped} primitive(s) dropped: coordinates or widths are not finite or lie more than 1 km from the origin"
        ),
    )
    .with_context(layer.to_string())
}

fn drop_out_of_range(doc: &mut SourceDocument) {
    for layer in &mut doc.layers {
        let before = layer.primitives.len();
        layer.primitives.retain(|prim| match prim {
            Primitive::Path { pline, width } => in_range(pline) && width.is_none_or(width_in_range),
            Primitive::Hatch { loops, .. } => loops.iter().all(in_range),
        });
        let dropped = before - layer.primitives.len();
        if dropped > 0 {
            doc.diagnostics.push(out_of_range(dropped, &layer.name));
        }
    }
}

fn read_unchecked(
    format: SourceFormat,
    name: &str,
    bytes: &[u8],
    opts: &ReadOptions,
) -> Result<SourceDocument, ReadError> {
    match format {
        SourceFormat::Dxf => dxf::read::read_bytes(bytes, opts).map_err(|e| ReadError {
            format: Some(format),
            message: e.to_string(),
        }),
        SourceFormat::Gerber => crate::gerber::read_bytes(name, bytes, opts),
        SourceFormat::Svg => crate::svg::read_bytes(name, bytes, opts),
        SourceFormat::Pdf => crate::pdf::read_bytes(name, bytes, opts),
        SourceFormat::Gds => crate::gds::read_bytes(name, bytes, opts),
        SourceFormat::Ipc2581 => crate::ipc::read_bytes(name, bytes, opts),
    }
}

/// Case-insensitive glob with `*` (any run) and `?` (one character); no character classes,
/// no escapes, so a pattern can never be expensive: this is linear in the text for each
/// `*` segment (classic two-pointer matching with backtracking to the last `*`).
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let t: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn out_of_range_primitives_are_dropped_with_an_error() {
        let line = |layer: &str, x: &str| {
            format!("  0\nLINE\n  8\n{layer}\n 10\n0\n 20\n0\n 11\n{x}\n 21\n1\n")
        };
        let dxf = format!(
            "  0\nSECTION\n  2\nENTITIES\n{}{}{}  0\nENDSEC\n  0\nEOF\n",
            line("ok", "5"),
            line("far", "2e6"),
            line("far", "1e400")
        );
        let doc = read_any("f.dxf", dxf.as_bytes(), &ReadOptions::default()).unwrap();
        assert_eq!(doc.layer("ok").unwrap().primitives.len(), 1);
        assert_eq!(doc.layer("far").unwrap().primitives.len(), 0);
        let d: Vec<_> = doc
            .diagnostics
            .iter()
            .filter(|d| d.code == "source.out_of_range")
            .collect();
        assert_eq!(d.len(), 1);
        assert!(
            d[0].message.starts_with("2 primitive(s)"),
            "{}",
            d[0].message
        );
        assert_eq!(d[0].context.as_deref(), Some("far"));
    }

    #[test]
    fn glob_semantics() {
        assert!(glob_match("*.gtl", "board.GTL"));
        assert!(glob_match("*-F_Cu.gbr", "proj-F_Cu.gbr"));
        assert!(!glob_match("*.gtl", "board.gbl"));
        assert!(glob_match("Copper,L?,Top", "copper,l1,top"));
        assert!(glob_match("Profile*", "Profile,NP"));
        assert!(glob_match("*", ""));
        assert!(!glob_match("?", ""));
        assert!(glob_match("a*b*c", "aXXbYYc"));
        assert!(!glob_match("a*b*c", "aXXbYY"));
        assert!(glob_match("", ""));
        assert!(!glob_match("", "x"));
    }

    #[test]
    fn detection_prefers_content_over_extension() {
        assert_eq!(
            detect_format("x.txt", b"%PDF-1.4\n"),
            Some(SourceFormat::Pdf)
        );
        assert_eq!(
            detect_format("x.gm1", b"G04 hi*\n%FSLAX24Y24*%\n%MOMM*%\n"),
            Some(SourceFormat::Gerber)
        );
        assert_eq!(
            detect_format("x.dxf", b"  0\nSECTION\n  2\nHEADER\n"),
            Some(SourceFormat::Dxf)
        );
        assert_eq!(
            detect_format(
                "x.svg",
                b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>"
            ),
            Some(SourceFormat::Svg)
        );
        assert_eq!(
            detect_format(
                "x.xml",
                b"<?xml version=\"1.0\"?>\n<IPC-2581 revision=\"C\">"
            ),
            Some(SourceFormat::Ipc2581)
        );
        assert_eq!(
            detect_format("x.gds", &[0, 6, 0, 2, 0, 7, 0, 0x1c, 1, 2]),
            Some(SourceFormat::Gds)
        );
        assert_eq!(detect_format("x.GTL", b""), Some(SourceFormat::Gerber));
        assert_eq!(detect_format("x.bin", b"\x01\x02\x03"), None);
    }

    #[test]
    fn unknown_formats_are_refused_with_a_message() {
        let e = read_any("blob.bin", b"\x01\x02", &ReadOptions::default()).unwrap_err();
        assert!(e.message.contains("unrecognised"));
        let e = read_any("x.svg", b"<svg", &ReadOptions::default()).unwrap_err();
        assert_eq!(e.format, Some(SourceFormat::Svg));
        let d = read_any(
            "x.gtl",
            b"%FSLAX24Y24*%%MOMM*%%ADD10C,1*%D10*X0Y0D03*M02*",
            &ReadOptions::default(),
        )
        .unwrap();
        assert_eq!(d.format, SourceFormat::Gerber);
        assert_eq!(d.layers[0].name, "x.gtl");
    }
}
