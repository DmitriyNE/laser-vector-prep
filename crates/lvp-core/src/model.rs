//! Configuration model: what a profile stores. Pure data with stable ids; serde mirrors
//! the JSON schema one to one (camelCase). Geometry lives elsewhere; nothing here holds
//! source drawing bytes.

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::region::LoopRule;

/// Current profile schema version. Every change after deployment bumps it together with a
/// migration in `profile` (v1 was deployed on 2026-10-25; v2 adds the audit width, v3 the
/// patterns of 2026-10-26, v4 heal layers, v5 transform layers).
pub const SCHEMA_VERSION: u32 = 5;

macro_rules! id_type {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(
            Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
        )]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(s: impl Into<String>) -> Self {
                Self(s.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id_type!(SourceId, "Stable id of a source-layer slot in a profile.");
id_type!(LayerId, "Stable id of a working layer.");
id_type!(PassId, "Stable id of a pattern pass.");
id_type!(GroupId, "Stable id of an output colour group.");

/// Exact RGB stroke colour of an output group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const BLUE: Rgb = Rgb(0, 0, 255);
    pub const RED: Rgb = Rgb(255, 0, 0);
    pub const BLACK: Rgb = Rgb(0, 0, 0);
    pub const GREEN: Rgb = Rgb(0, 160, 0);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SourceFormat {
    Dxf,
    Gerber,
    Svg,
    Pdf,
    Gds,
    #[serde(rename = "ipc2581")]
    Ipc2581,
}

/// Ordered matching rules binding a profile slot to imported source layers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MatchRule {
    /// Exact source layer name, optionally restricted to one input format.
    #[serde(rename_all = "camelCase")]
    LayerName {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<SourceFormat>,
        name: String,
    },
    /// Explicit user mapping to a layer of a specific file (by file name).
    #[serde(rename_all = "camelCase")]
    FileLayer { file: String, name: String },
    /// Case-insensitive glob (`*`, `?`) on the file name, optionally restricted to one
    /// format; meant for one-layer-per-file formats such as Gerber (`*.gtl`, `*-F_Cu.gbr`).
    /// Matches every non-empty layer of the file, so it is ambiguous on multi-layer files.
    #[serde(rename_all = "camelCase")]
    FileName {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<SourceFormat>,
        pattern: String,
    },
    /// Case-insensitive glob on the layer's declared function (Gerber X2 `TF.FileFunction`
    /// such as `Copper,L1,Top`, IPC-2581 `layerFunction`), independent of names.
    #[serde(rename_all = "camelCase")]
    Function { pattern: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceBinding {
    pub id: SourceId,
    pub name: String,
    /// A missing required binding blocks every output depending on it.
    #[serde(default)]
    pub required: bool,
    pub rules: Vec<MatchRule>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum GeometryKind {
    /// Filled planar area with holes.
    Region,
    /// Centrelines, open or closed; never implicitly an area.
    Linework,
    /// A bounded domain derived from a reference set by an [`EnvelopeProvider`]; a region
    /// meant to be subtracted from (negative artwork) or clipped against. Reference-only
    /// by default: it never marks unless a pass is added deliberately.
    Envelope,
}

/// How an envelope layer turns its reference set (group A) into a bounded region.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "provider", rename_all = "camelCase")]
pub enum EnvelopeProvider {
    /// The filled interior of the reference region itself (holes included): a named
    /// boundary such as a mechanical outline.
    NamedBoundary,
    /// Axis-aligned bounding box of the reference set, grown by a signed margin.
    #[serde(rename_all = "camelCase")]
    BoundingBox { margin_mm: f64 },
    /// Smallest enclosing circle of the reference set, grown by a radial margin.
    #[serde(rename_all = "camelCase")]
    BoundingCircle { margin_mm: f64 },
    /// `buffer(reference_region, distance)` with the given corner joins (round by default).
    #[serde(rename_all = "camelCase")]
    Buffer {
        distance_mm: f64,
        #[serde(default, skip_serializing_if = "JoinStyle::is_round")]
        join: JoinStyle,
    },
    /// `buffer(convexHull(reference), distance)` with the given corner joins.
    #[serde(rename_all = "camelCase")]
    ConvexHull {
        distance_mm: f64,
        #[serde(default, skip_serializing_if = "JoinStyle::is_round")]
        join: JoinStyle,
    },
}

/// Healing of a linework layer (a heal layer): open paths whose ends meet within the
/// tolerance are joined into longer paths and closed loops, so that an outline drawn in
/// separate pieces can bound a region (D40).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Heal {
    /// Largest gap between two ends that are joined (mm). Gaps up to 1 µm close by moving
    /// both ends together; wider ones are bridged by a straight segment.
    #[serde(default = "default_heal_tolerance")]
    pub tolerance_mm: f64,
}

fn default_heal_tolerance() -> f64 {
    crate::heal::SNAP_MM
}

impl Default for Heal {
    fn default() -> Self {
        Self {
            tolerance_mm: default_heal_tolerance(),
        }
    }
}

/// A transform layer's transform (schema v5, D43): the layer's result, after its operation
/// and healing, scaled along x and y, mirrored, rotated counter-clockwise, in that order
/// about the centre of `pivot`'s bounds, then moved by the offset. Arcs stay exact unless
/// the two scales differ, which flattens them within 1 µm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LayerTransform {
    #[serde(default = "default_one_f64")]
    pub scale_x: f64,
    #[serde(default = "default_one_f64")]
    pub scale_y: f64,
    /// Negate x about the pivot (mirror left to right).
    #[serde(default)]
    pub flip_x: bool,
    /// Negate y about the pivot (mirror top to bottom).
    #[serde(default)]
    pub flip_y: bool,
    /// Counter-clockwise, degrees.
    #[serde(default)]
    pub rotate_deg: f64,
    #[serde(default)]
    pub offset_x_mm: f64,
    #[serde(default)]
    pub offset_y_mm: f64,
    /// The operand whose bounds' centre the transform pivots about: a slot or a layer (the
    /// board outline, so that layers transformed alike stay registered). Absent: this
    /// layer's own result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pivot: Option<Operand>,
}

impl Default for LayerTransform {
    fn default() -> Self {
        Self {
            scale_x: 1.0,
            scale_y: 1.0,
            flip_x: false,
            flip_y: false,
            rotate_deg: 0.0,
            offset_x_mm: 0.0,
            offset_y_mm: 0.0,
            pivot: None,
        }
    }
}

impl LayerTransform {
    /// The transform about `pivot` (the centre of the pivot operand's bounds). Rotations by
    /// whole quarter turns are exact.
    pub fn affine(&self, pivot: crate::geom::Point) -> crate::affine::Affine {
        use crate::affine::Affine;
        let sx = if self.flip_x {
            -self.scale_x
        } else {
            self.scale_x
        };
        let sy = if self.flip_y {
            -self.scale_y
        } else {
            self.scale_y
        };
        let deg = self.rotate_deg.rem_euclid(360.0);
        let rotation = if deg % 90.0 == 0.0 {
            Affine::quarter_turns((deg / 90.0) as u8)
        } else {
            Affine::rotate(deg.to_radians())
        };
        Affine::scale(sx, sy)
            .then(&rotation)
            .about(pivot)
            .then(&Affine::translate(self.offset_x_mm, self.offset_y_mm))
    }
}

/// How an offset turns a corner it moves away from: an exact arc around the corner (round),
/// the two offset edges extended until they meet (miter, bevelled when the tip would lie
/// farther than `limit` × distance from the corner), or a straight chord (bevel).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum JoinStyle {
    #[default]
    Round,
    Miter {
        #[serde(default = "default_miter_limit")]
        limit: f64,
    },
    Bevel,
}

fn default_miter_limit() -> f64 {
    4.0
}

impl JoinStyle {
    pub fn is_round(&self) -> bool {
        matches!(self, JoinStyle::Round)
    }
}

/// How a layer combines its two operand groups: `union(inputs) op union(operands)`.
/// For `Union` both groups are simply merged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum LayerOp {
    Union,
    Intersection,
    Subtraction,
    Xor,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Operand {
    Source(SourceId),
    Layer(LayerId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum LoopRuleCfg {
    EvenOdd,
    NonZero,
    MergeThenNest,
}

impl From<LoopRuleCfg> for LoopRule {
    fn from(v: LoopRuleCfg) -> Self {
        match v {
            LoopRuleCfg::EvenOdd => LoopRule::EvenOdd,
            LoopRuleCfg::NonZero => LoopRule::NonZero,
            LoopRuleCfg::MergeThenNest => LoopRule::MergeThenNest,
        }
    }
}

/// How open source linework contributes to a region layer.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum StrokeWidth {
    /// Open paths are an error in a region layer.
    None,
    /// Use the width the source carried (DXF polyline widths); widthless paths are errors.
    Original,
    /// Expand every open path with this width in mm.
    #[serde(rename_all = "camelCase")]
    Fixed { mm: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Interpretation {
    #[serde(default = "default_loop_rule")]
    pub loop_rule: LoopRuleCfg,
    #[serde(default = "default_stroke_width")]
    pub stroke_width: StrokeWidth,
}

fn default_loop_rule() -> LoopRuleCfg {
    LoopRuleCfg::MergeThenNest
}

fn default_stroke_width() -> StrokeWidth {
    StrokeWidth::Original
}

impl Default for Interpretation {
    fn default() -> Self {
        Self {
            loop_rule: default_loop_rule(),
            stroke_width: default_stroke_width(),
        }
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn default_true() -> bool {
    true
}

/// Geometric path-generation strategy. Creates geometry, never machine settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Pattern {
    /// Source centrelines as they are (region layers contribute their boundaries).
    #[serde(rename_all = "camelCase")]
    Passthrough {
        /// Drop vertices that deviate less than this from the path (mm); absent keeps all.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        simplify_mm: Option<f64>,
        #[serde(default)]
        reverse: bool,
    },
    /// Iterative inward offsets from the boundary; rings stay closed, collapsed cores get
    /// an open centreline when `gap_fill` is on. Marked inward, outward, or in whatever
    /// order the path optimizer finds best (`ring_order`).
    #[serde(rename_all = "camelCase")]
    ContourFill {
        /// Centreline distance between rings (mm).
        pitch_mm: f64,
        /// Distance of the first ring from the boundary; default `pitch / 2`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_offset_mm: Option<f64>,
        #[serde(default = "default_true")]
        gap_fill: bool,
        /// How far beyond the innermost ring the centreline gap fill starts: the swept
        /// half-width credited to the last ring. Default `pitch / 2`. Larger values keep the
        /// gap-fill centrelines farther from the last ring (less double exposure); smaller
        /// values fill narrower cores.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_spacing_mm: Option<f64>,
        /// Simplifying tolerance for the rings' straight runs (mm, Douglas-Peucker; arcs are
        /// kept exactly); absent keeps every vertex. Clamped to a quarter of the pitch.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        simplify_mm: Option<f64>,
        /// Order the rings are marked in. Schema v3.
        #[serde(default, skip_serializing_if = "RingOrder::is_any")]
        ring_order: RingOrder,
        /// Join each run of nested rings into one path: a straight connector a pitch long
        /// leads from each ring into the next, marked like the rings. Schema v3.
        #[serde(default, skip_serializing_if = "is_false")]
        link: bool,
    },
    /// Trace the region boundary (outers and holes) at a geometric offset, optionally as
    /// several rings. Kerf compensation is a user-entered distance, applied outward from the
    /// filled area (outers grow, holes shrink), never assumed.
    #[serde(rename_all = "camelCase")]
    BoundaryTrace {
        #[serde(default)]
        side: OffsetSide,
        /// Distance from the boundary in the direction of `side` (mm).
        #[serde(default)]
        offset_mm: f64,
        /// Beam/kerf width to compensate (mm); half of it is applied outward.
        #[serde(default)]
        kerf_mm: f64,
        /// Number of rings; rings after the first step further in the direction of `side`
        /// (inward for `on`).
        #[serde(default = "default_one")]
        rings: u32,
        #[serde(default)]
        ring_spacing_mm: f64,
        /// Reverse every path's direction.
        #[serde(default)]
        reverse: bool,
        /// Emit holes before the outer contour that contains them (cutting order).
        #[serde(default = "default_true")]
        inner_first: bool,
        /// Corner joins of the offset rings (round, miter, bevel).
        #[serde(default, skip_serializing_if = "JoinStyle::is_round")]
        join: JoinStyle,
    },
    /// Single-line engraving of thin features (outlined text, traces): the region's medial
    /// axis as centrelines, open where it branches or ends, closed where it loops. Schema v3.
    #[serde(rename_all = "camelCase")]
    Centreline {
        /// Leave out centrelines shorter than this (mm); absent keeps every one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_length_mm: Option<f64>,
        /// Drop vertices that deviate less than this from the line (mm); absent keeps all.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        simplify_mm: Option<f64>,
    },
    /// Equally spaced parallel scanlines clipped to the region and its holes.
    #[serde(rename_all = "camelCase")]
    Hatch {
        pitch_mm: f64,
        /// Measured in document coordinates (degrees, counter-clockwise from +x).
        #[serde(default)]
        angle_deg: f64,
        /// Lines lie at `phase + k * pitch` across the rotated frame: a global lattice, so
        /// adjacent layers with the same parameters stay aligned.
        #[serde(default)]
        phase_mm: f64,
        /// Alternate row direction (bidirectional) instead of unidirectional.
        #[serde(default = "default_true")]
        serpentine: bool,
        /// Shrink the region by this much before hatching (edge coverage control).
        #[serde(default)]
        inset_mm: f64,
        /// Join consecutive rows into zigzag paths where a stretch of the boundary at most
        /// this long leads from the end of one to the start of the next (mm); absent
        /// keeps every row separate. Schema v3.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link_mm: Option<f64>,
    },
    /// Independent hatches at several angles.
    #[serde(rename_all = "camelCase")]
    CrossHatch {
        pitch_mm: f64,
        angles_deg: Vec<f64>,
        #[serde(default)]
        phase_mm: f64,
        #[serde(default = "default_true")]
        serpentine: bool,
        #[serde(default)]
        inset_mm: f64,
        /// Join consecutive rows into zigzag paths where a stretch of the boundary at most
        /// this long leads from the end of one to the start of the next (mm); absent
        /// keeps every row separate. Schema v3.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link_mm: Option<f64>,
    },
    /// Perimeter shells followed by a hatch of the remaining interior.
    #[serde(rename_all = "camelCase")]
    BoundaryHatch {
        #[serde(default = "default_one")]
        shells: u32,
        shell_pitch_mm: f64,
        /// Gap between the innermost shell and the hatch area (mm).
        #[serde(default)]
        inset_mm: f64,
        pitch_mm: f64,
        #[serde(default = "default_angles")]
        angles_deg: Vec<f64>,
        #[serde(default)]
        phase_mm: f64,
        #[serde(default = "default_true")]
        serpentine: bool,
        /// Join consecutive rows into zigzag paths where a stretch of the boundary at most
        /// this long leads from the end of one to the start of the next (mm); absent
        /// keeps every row separate. Schema v3.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link_mm: Option<f64>,
    },
    /// Tiny marks on a lattice clipped to the region: finite paths (a small circle or a
    /// short dash), never zero-length points. Schema v3.
    #[serde(rename_all = "camelCase")]
    Dots {
        #[serde(default)]
        lattice: Lattice,
        /// Distance between neighbouring dots (mm).
        pitch_mm: f64,
        /// Direction of the lattice rows, in document coordinates (degrees).
        #[serde(default)]
        angle_deg: f64,
        /// Offset of the lattice from the document origin along both its axes (mm), so
        /// neighbouring regions share one lattice.
        #[serde(default)]
        phase_mm: f64,
        #[serde(default)]
        shape: DotShape,
        /// Circle diameter or dash length (mm).
        size_mm: f64,
        /// Keep dot centres this far inside the boundary (mm).
        #[serde(default)]
        inset_mm: f64,
    },
}

/// Where the dots of a dot pattern sit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
pub enum Lattice {
    /// Rows and columns a pitch apart.
    Square,
    /// Every dot a pitch from its six neighbours.
    #[default]
    Hex,
    /// The hex lattice with every dot moved by a fixed pseudo-random offset of up to 0.3
    /// pitch: an irregular stipple, the same on every run.
    Stipple,
}

/// The mark each dot of a dot pattern is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
pub enum DotShape {
    /// A closed circle of the given diameter.
    #[default]
    Circle,
    /// A straight dash of the given length along the lattice rows.
    Dash,
}

fn default_one() -> u32 {
    1
}

fn default_angles() -> Vec<f64> {
    vec![0.0]
}

/// The order of a contour fill's rings: a constraint every path order keeps, not a
/// preference. Each ring (and gap-fill centreline) is tied to the ring just outside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
pub enum RingOrder {
    /// Whatever order the path optimizer finds best.
    #[default]
    Any,
    /// From the boundary towards the core: each ring after the one outside it.
    Inward,
    /// From the core towards the boundary: each ring before the one outside it.
    Outward,
}

impl RingOrder {
    pub fn is_any(&self) -> bool {
        *self == RingOrder::Any
    }
}

/// Breaks in a pass's paths. Geometry only: a break is where no path runs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Breaks {
    /// Perforation: marks and gaps of fixed lengths along every path, from its start.
    #[serde(rename_all = "camelCase")]
    Dashes {
        mark_mm: f64,
        gap_mm: f64,
        /// Shift of the dash pattern along the path (mm).
        #[serde(default)]
        offset_mm: f64,
    },
    /// Tabs: `count` gaps of `width_mm`, evenly spaced along every closed path, that keep
    /// a cut part attached. Open paths are left whole.
    #[serde(rename_all = "camelCase")]
    Tabs { count: u32, width_mm: f64 },
}

/// Which side of the boundary a trace runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
pub enum OffsetSide {
    Inside,
    #[default]
    On,
    Outside,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Pass {
    pub id: PassId,
    pub name: String,
    pub pattern: Pattern,
    /// Dashes or tabs cut into the pattern's paths. Schema v3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breaks: Option<Breaks>,
    pub group: GroupId,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkingLayer {
    pub id: LayerId,
    pub name: String,
    pub kind: GeometryKind,
    /// Group A, combined by union.
    pub inputs: Vec<Operand>,
    /// Group B, combined by union; the right-hand side of `op`. Unused for `Union`.
    #[serde(default)]
    pub operands: Vec<Operand>,
    pub op: LayerOp,
    /// Required when `kind` is `Envelope`; ignored otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub envelope: Option<EnvelopeProvider>,
    /// Linework only: join the loose ends of the merged inputs. Schema v4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heal: Option<Heal>,
    /// Move, mirror, rotate or scale the layer's result (a transform layer). Schema v5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<LayerTransform>,
    #[serde(default)]
    pub interpretation: Interpretation,
    #[serde(default)]
    pub passes: Vec<Pass>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Visible and usable as an operand, but never emits marks of its own.
    #[serde(default)]
    pub reference_only: bool,
}

impl WorkingLayer {
    /// Everything the layer reads: its inputs, its operands and its transform's pivot.
    pub fn dependencies(&self) -> impl Iterator<Item = &Operand> {
        self.inputs
            .iter()
            .chain(&self.operands)
            .chain(self.transform.as_ref().and_then(|t| t.pivot.as_ref()))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OutputGroup {
    pub id: GroupId,
    pub name: String,
    pub color: Rgb,
    /// PDF stroke width override (mm); absent uses the export default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_width_mm: Option<f64>,
    #[serde(default = "default_true")]
    pub export: bool,
    #[serde(default = "default_true")]
    pub visible: bool,
    /// Per-group path-order mode; absent follows the profile's optimizer mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_mode: Option<OptimizerMode>,
    /// Effective marking width (mm) the coverage audit assumes each path sweeps: a
    /// geometric surrogate set by the user, not an exposure model. Absent turns the audit
    /// off for the group's passes. Schema v2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit_width_mm: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportSettings {
    /// Cosmetic PDF stroke width (mm). 0.0254 mm = 1 mil, the validated style.
    pub stroke_width_mm: f64,
    /// Page margin around the geometry bounds (mm).
    pub margin_mm: f64,
    /// One PDF per output group instead of one colour-separated file.
    pub separate_files: bool,
    /// Largest deviation of the Bézier curves the PDF export writes for arcs (mm). DXF and
    /// SVG exports write arcs exactly. (The name is kept for profile compatibility.)
    pub flatten_tolerance_mm: f64,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            stroke_width_mm: 0.0254,
            margin_mm: 5.0,
            separate_files: false,
            flatten_tolerance_mm: 0.001,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
pub enum OptimizerMode {
    AsGenerated,
    /// The default for new profiles (owner decision, 2026-10-25).
    #[default]
    MinimumJump,
    BleedAware,
}

/// Path-order planning within each output group (spec §7). Everything here is geometric
/// prediction under the stated assumption of straight beam-off jumps between emitted path
/// endpoints; nothing is a machine setting or a calibrated dose.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OptimizerSettings {
    #[serde(default)]
    pub mode: OptimizerMode,
    /// Assumed width of a jump's influence footprint (mm): the geometric surrogate used for
    /// the bleed penalty and the heatmap.
    #[serde(default = "default_footprint")]
    pub footprint_mm: f64,
    /// Weight of the bleed penalty (squared footprint overlap over protected regions, in
    /// mm) relative to jump length (mm) in `bleedAware` mode.
    #[serde(default = "default_one_f64")]
    pub bleed_weight: f64,
    /// Working layers whose regions are protected (keep-clear): the bleed penalty and the
    /// heatmap are evaluated over their union. Empty means no protected region.
    #[serde(default)]
    pub protected: Vec<LayerId>,
    /// Raster cell size for the footprint model (mm); coarsened automatically for very
    /// large groups.
    #[serde(default = "default_cell")]
    pub cell_mm: f64,
    /// Assumed position of the beam before the first path, if the user knows it. Never
    /// invented.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_mm: Option<[f64; 2]>,
    /// Assumed position the beam returns to after the last path, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_mm: Option<[f64; 2]>,
    /// Upper bound on local-improvement sweeps (determinism and bounded time).
    #[serde(default = "default_sweeps")]
    pub max_sweeps: u32,
}

fn default_footprint() -> f64 {
    0.1
}

fn default_one_f64() -> f64 {
    1.0
}

fn default_cell() -> f64 {
    0.05
}

fn default_sweeps() -> u32 {
    20
}

impl Default for OptimizerSettings {
    fn default() -> Self {
        Self {
            mode: OptimizerMode::default(),
            footprint_mm: default_footprint(),
            bleed_weight: default_one_f64(),
            protected: Vec::new(),
            cell_mm: default_cell(),
            start_mm: None,
            end_mm: None,
            max_sweeps: default_sweeps(),
        }
    }
}

/// A geometry-preparation profile: everything needed to turn matching source layers into
/// output groups on a clean browser. No laser parameters, no drawing data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub schema_version: u32,
    pub profile_id: String,
    pub name: String,
    #[serde(default)]
    pub source_bindings: Vec<SourceBinding>,
    #[serde(default)]
    pub working_layers: Vec<WorkingLayer>,
    #[serde(default)]
    pub output_groups: Vec<OutputGroup>,
    #[serde(default)]
    pub export: ExportSettings,
    #[serde(default)]
    pub optimizer: OptimizerSettings,
}

impl Profile {
    pub fn empty(profile_id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            profile_id: profile_id.into(),
            name: name.into(),
            source_bindings: Vec::new(),
            working_layers: Vec::new(),
            output_groups: Vec::new(),
            export: ExportSettings::default(),
            optimizer: OptimizerSettings::default(),
        }
    }

    pub fn layer(&self, id: &LayerId) -> Option<&WorkingLayer> {
        self.working_layers.iter().find(|l| &l.id == id)
    }

    pub fn group(&self, id: &GroupId) -> Option<&OutputGroup> {
        self.output_groups.iter().find(|g| &g.id == id)
    }

    pub fn binding(&self, id: &SourceId) -> Option<&SourceBinding> {
        self.source_bindings.iter().find(|b| &b.id == id)
    }
}
