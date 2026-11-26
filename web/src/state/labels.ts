// Short labels for profile objects, shared by the layer list and the graph view.

import type { LayerTransform, MatchRule, Operand, Pass, WorkingLayer } from "../core/types.js";

/** Everything a layer reads: its inputs, its operands and its transform's pivot. */
export const layerReads = (l: WorkingLayer): Operand[] => [...l.inputs, ...l.operands, ...(l.transform?.pivot ? [l.transform.pivot] : [])];

export function patternLabel(p: Pass): string {
  const b = p.breaks;
  const breaks = !b ? "" : b.kind === "tabs" ? ` · ${b.count} tab${b.count === 1 ? "" : "s"}` : ` · dashed ${b.markMm}/${b.gapMm}`;
  return baseLabel(p) + breaks;
}

function baseLabel(p: Pass): string {
  const pt = p.pattern;
  switch (pt.kind) {
    case "contourFill":
      return `contour ${pt.pitchMm} mm${pt.gapFill ? " +gap" : ""}${pt.ringOrder && pt.ringOrder !== "any" ? ` ${pt.ringOrder}` : ""}${pt.link ? " linked" : ""}`;
    case "boundaryTrace":
      return `trace ${pt.side}${pt.offsetMm ? ` ${pt.offsetMm} mm` : ""}${pt.kerfMm ? ` kerf ${pt.kerfMm}` : ""}${pt.rings > 1 ? ` ×${pt.rings}` : ""}${pt.join && pt.join.kind !== "round" ? ` ${pt.join.kind}` : ""}`;
    case "dots":
      return `${pt.lattice} ${pt.shape === "dash" ? "dashes" : "dots"} ${pt.pitchMm} mm`;
    case "centreline":
      return `centreline${pt.minLengthMm ? ` ≥ ${pt.minLengthMm} mm` : ""}`;
    case "hatch":
      return `hatch ${pt.pitchMm} mm @ ${pt.angleDeg}°${pt.linkMm ? " linked" : ""}`;
    case "crossHatch":
      return `crosshatch ${pt.pitchMm} mm @ ${pt.anglesDeg.join("/")}°${pt.linkMm ? " linked" : ""}`;
    case "boundaryHatch":
      return `${pt.shells} shell${pt.shells === 1 ? "" : "s"} + hatch ${pt.pitchMm} mm${pt.linkMm ? " linked" : ""}`;
    default:
      return "passthrough";
  }
}

export function envelopeLabel(l: WorkingLayer): string {
  const e = l.envelope;
  if (!e) return "envelope";
  switch (e.provider) {
    case "namedBoundary":
      return "named boundary";
    case "boundingBox":
      return `box +${e.marginMm} mm`;
    case "boundingCircle":
      return `circle +${e.marginMm} mm`;
    case "buffer":
      return `buffer ${e.distanceMm} mm${e.join && e.join.kind !== "round" ? ` ${e.join.kind}` : ""}`;
    case "convexHull":
      return `hull +${e.distanceMm} mm${e.join && e.join.kind !== "round" ? ` ${e.join.kind}` : ""}`;
  }
}

/** A layer's kind as shown on its tag: linework that heals is a heal layer. */
export function kindLabel(l: WorkingLayer): string {
  return l.kind === "linework" && l.heal ? "heal" : l.kind;
}

/** A length in mm as nm, µm or mm, whichever reads shortest. */
export function lengthLabel(mm: number): string {
  const [v, unit] = mm < 1e-3 ? [mm * 1e6, "nm"] : mm < 1 ? [mm * 1e3, "µm"] : [mm, "mm"];
  return `${Number(v.toPrecision(3))} ${unit}`;
}

export function opLabel(l: WorkingLayer): string {
  const t = l.transform ? ` · ${transformLabel(l.transform)}` : "";
  if (l.kind === "envelope") return envelopeLabel(l) + t;
  if (l.kind === "linework" && l.heal) return `joins ends ≤ ${lengthLabel(l.heal.toleranceMm)}${t}`;
  return (l.op === "union" ? "union" : l.op === "intersection" ? "A ∩ B" : l.op === "subtraction" ? "A − B" : "A xor B") + t;
}

/** What a transform does, briefly: "flip X 90° ×1.001/0.999 +100,0 mm". */
export function transformLabel(t: LayerTransform): string {
  const parts = [];
  if (t.flipX) parts.push("flip X");
  if (t.flipY) parts.push("flip Y");
  if (t.rotateDeg % 360) parts.push(`${t.rotateDeg}°`);
  if (t.scaleX !== 1 || t.scaleY !== 1) parts.push(t.scaleX === t.scaleY ? `×${t.scaleX}` : `×${t.scaleX}/${t.scaleY}`);
  if (t.offsetXMm || t.offsetYMm) parts.push(`+${t.offsetXMm},${t.offsetYMm} mm`);
  return parts.length ? parts.join(" ") : "transform";
}

export const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

/** Path count of a linework layer, with the loose ends a heal layer left. */
export const lineworkStats = (s: { paths: number; looseEnds: number }) =>
  plural(s.paths, "path") + (s.looseEnds ? `, ${plural(s.looseEnds, "loose end")}` : "");

export function ruleText(r: MatchRule): string {
  switch (r.kind) {
    case "layerName":
      return `name "${r.name}"${r.format ? ` (${r.format})` : ""}`;
    case "fileLayer":
      return `${r.file} : ${r.name}`;
    case "fileName":
      return `file ${r.pattern}${r.format ? ` (${r.format})` : ""}`;
    case "function":
      return `function ${r.pattern}`;
  }
}
