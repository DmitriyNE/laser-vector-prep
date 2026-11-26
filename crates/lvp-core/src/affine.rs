//! Planar affine transforms of polylines and regions: DXF block inserts, the placement an
//! import applies to a file, and transform layers.
//!
//! A similarity (rotation, uniform scale, translation, mirror) maps arcs to arcs, so bulges
//! carry over exactly, negated under a mirror. Any other transform turns arcs into ellipse
//! arcs, so those polylines are flattened within a tolerance first.

use cavalier_contours::polyline::{PlineSource, PlineSourceMut, PlineVertex};

use crate::geom::Point;
use crate::pline::{self, Pline};
use crate::region::Region;

/// `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Affine {
    pub const IDENTITY: Affine = Affine {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    pub fn translate(dx: f64, dy: f64) -> Affine {
        Affine {
            e: dx,
            f: dy,
            ..Affine::IDENTITY
        }
    }

    pub fn scale(sx: f64, sy: f64) -> Affine {
        Affine {
            a: sx,
            d: sy,
            ..Affine::IDENTITY
        }
    }

    /// Counter-clockwise rotation about the origin by `rad` radians.
    pub fn rotate(rad: f64) -> Affine {
        let (s, c) = rad.sin_cos();
        Affine {
            a: c,
            b: s,
            c: -s,
            d: c,
            e: 0.0,
            f: 0.0,
        }
    }

    /// Counter-clockwise rotation by `turns` quarter turns, exact: no rounding of sines.
    pub fn quarter_turns(turns: u8) -> Affine {
        let (s, c) = match turns % 4 {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        };
        Affine {
            a: c,
            b: s,
            c: -s,
            d: c,
            e: 0.0,
            f: 0.0,
        }
    }

    /// `self` applied about `pivot` instead of the origin.
    pub fn about(&self, pivot: Point) -> Affine {
        Affine::translate(-pivot.x, -pivot.y)
            .then(self)
            .then(&Affine::translate(pivot.x, pivot.y))
    }

    pub fn apply(&self, p: Point) -> Point {
        Point::new(
            self.a * p.x + self.c * p.y + self.e,
            self.b * p.x + self.d * p.y + self.f,
        )
    }

    /// `self` first, then `outer`.
    pub fn then(&self, outer: &Affine) -> Affine {
        Affine {
            a: outer.a * self.a + outer.c * self.b,
            b: outer.b * self.a + outer.d * self.b,
            c: outer.a * self.c + outer.c * self.d,
            d: outer.b * self.c + outer.d * self.d,
            e: outer.a * self.e + outer.c * self.f + outer.e,
            f: outer.b * self.e + outer.d * self.f + outer.f,
        }
    }

    pub fn det(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    /// Whether the transform mirrors (reverses orientation).
    pub fn mirrors(&self) -> bool {
        self.det() < 0.0
    }

    /// Uniform scale factor (geometric mean of the singular values), the factor a stroke
    /// width scales by.
    pub fn scale_factor(&self) -> f64 {
        self.det().abs().sqrt()
    }

    /// The most the transform stretches any length (largest singular value): what a chord
    /// deviation grows by.
    pub fn max_stretch(&self) -> f64 {
        let sum = self.a * self.a + self.b * self.b + self.c * self.c + self.d * self.d;
        let det = self.det();
        let disc = (sum * sum - 4.0 * det * det).max(0.0).sqrt();
        ((sum + disc) / 2.0).sqrt()
    }

    /// Rotation + uniform scale + optional mirror: arcs stay arcs.
    pub fn is_similarity(&self) -> bool {
        let c1 = self.a * self.a + self.b * self.b;
        let c2 = self.c * self.c + self.d * self.d;
        let dot = self.a * self.c + self.b * self.d;
        let s = c1.max(c2).max(1e-300);
        (c1 - c2).abs() <= 1e-9 * s && dot.abs() <= 1e-9 * s
    }

    pub fn is_identity(&self) -> bool {
        *self == Affine::IDENTITY
    }

    pub fn is_finite(&self) -> bool {
        [self.a, self.b, self.c, self.d, self.e, self.f]
            .iter()
            .all(|v| v.is_finite())
    }
}

/// `p` under `xf`. Arcs stay exact under a similarity; otherwise the path is flattened
/// within `tolerance_mm` of the transformed curve first.
pub fn transform_pline(p: &Pline, xf: &Affine, tolerance_mm: f64) -> Pline {
    if xf.is_identity() {
        return p.clone();
    }
    let mut out = if p.is_closed() {
        Pline::new_closed()
    } else {
        Pline::new()
    };
    if xf.is_similarity() {
        let flip = if xf.mirrors() { -1.0 } else { 1.0 };
        for v in p.iter_vertexes() {
            let q = xf.apply(Point::new(v.x, v.y));
            out.add(q.x, q.y, v.bulge * flip);
        }
    } else {
        // Non-uniform scale turns arcs into ellipses: flatten first, in source units, finely
        // enough that the most stretched direction stays within the tolerance.
        let tol = tolerance_mm / xf.max_stretch().max(1e-12);
        if let Ok(pts) = pline::flatten(p, tol) {
            for q in pts {
                let t = xf.apply(q);
                out.add(t.x, t.y, 0.0);
            }
        }
    }
    out
}

/// `r` under `xf`. A mirror reverses every loop, so outers stay counter-clockwise and holes
/// clockwise.
pub fn transform_region(r: &Region, xf: &Affine, tolerance_mm: f64) -> Region {
    if xf.is_identity() {
        return r.clone();
    }
    let loops = r
        .loops
        .iter()
        .map(|l| {
            let mut t = transform_pline(l, xf, tolerance_mm);
            if xf.mirrors() {
                t.invert_direction_mut();
            }
            t
        })
        .collect();
    Region {
        loops,
        incomplete: r.incomplete,
    }
}

/// A vertex's position as a [`Point`].
pub fn vertex_point(v: PlineVertex<f64>) -> Point {
    Point::new(v.x, v.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arc::Arc;
    use proptest::prelude::*;

    fn close(a: Point, b: Point, tol: f64) -> bool {
        a.distance(b) <= tol
    }

    #[test]
    fn quarter_turns_are_exact() {
        let p = Point::new(3.0, 1.0);
        assert_eq!(Affine::quarter_turns(1).apply(p), Point::new(-1.0, 3.0));
        assert_eq!(Affine::quarter_turns(2).apply(p), Point::new(-3.0, -1.0));
        assert_eq!(Affine::quarter_turns(3).apply(p), Point::new(1.0, -3.0));
        assert_eq!(Affine::quarter_turns(4), Affine::IDENTITY);
    }

    #[test]
    fn max_stretch_is_the_largest_axis_scale() {
        let xf = Affine::scale(0.2, -4.0).then(&Affine::rotate(0.3));
        assert!((xf.max_stretch() - 4.0).abs() < 1e-12);
        assert!((Affine::rotate(1.0).max_stretch() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn about_keeps_the_pivot_in_place() {
        let pivot = Point::new(10.0, -4.0);
        let xf = Affine::scale(-2.0, 0.5)
            .then(&Affine::rotate(0.7))
            .about(pivot);
        assert!(close(xf.apply(pivot), pivot, 1e-12));
    }

    #[test]
    fn a_mirrored_region_keeps_outers_counter_clockwise() {
        let outer = pline::rect(Point::new(0.0, 0.0), Point::new(4.0, 2.0));
        let mut hole = pline::rect(Point::new(1.0, 0.5), Point::new(2.0, 1.5));
        hole.invert_direction_mut();
        let r = Region::from_resolved(vec![outer, hole]);
        let m = transform_region(&r, &Affine::scale(-1.0, 1.0), 1e-3);
        assert_eq!(m.outers().count(), 1);
        assert_eq!(m.holes().count(), 1);
        assert!((m.area() - r.area()).abs() < 1e-12);
        let b = m.bounds().unwrap();
        assert_eq!((b.min.x, b.max.x), (-4.0, 0.0));
    }

    proptest! {
        /// Composition applies the inner transform first.
        #[test]
        fn then_composes(
            r1 in -7.0..7.0f64, r2 in -7.0..7.0f64,
            sx in 0.1..5.0f64, sy in -5.0..-0.1f64,
            tx in -100.0..100.0f64, ty in -100.0..100.0f64,
            x in -50.0..50.0f64, y in -50.0..50.0f64,
        ) {
            let inner = Affine::rotate(r1).then(&Affine::scale(sx, sy));
            let outer = Affine::translate(tx, ty).then(&Affine::rotate(r2));
            let p = Point::new(x, y);
            let both = inner.then(&outer).apply(p);
            let step = outer.apply(inner.apply(p));
            prop_assert!(close(both, step, 1e-9 * (1.0 + step.x.abs() + step.y.abs())));
        }

        /// Under a similarity, mirrored or not, an arc's transformed midpoint is the
        /// midpoint of the transformed arc: bulges carry over exactly.
        #[test]
        fn similarities_keep_arcs_exact(
            bulge in -3.0..3.0f64, rot in -7.0..7.0f64, s in 0.01..100.0f64,
            mirror in any::<bool>(), tx in -100.0..100.0f64, ty in -100.0..100.0f64,
        ) {
            prop_assume!(bulge.abs() > 1e-3);
            let (a, b) = (Point::new(0.0, 0.0), Point::new(3.0, 1.0));
            let mut p = Pline::new();
            p.add(a.x, a.y, bulge);
            p.add(b.x, b.y, 0.0);
            let xf = Affine::scale(if mirror { -s } else { s }, s)
                .then(&Affine::rotate(rot))
                .then(&Affine::translate(tx, ty));
            let t = transform_pline(&p, &xf, 1e-3);
            prop_assert_eq!(t.vertex_count(), 2);
            let mid = Arc::from_bulge(a, b, bulge).unwrap().point_at(0.5);
            let v0 = vertex_point(t.at(0));
            let v1 = vertex_point(t.at(1));
            let tmid = Arc::from_bulge(v0, v1, t.at(0).bulge).unwrap().point_at(0.5);
            prop_assert!(close(xf.apply(mid), tmid, 1e-9 * s * (1.0 + tx.abs() + ty.abs())));
        }

        /// A non-uniform scale flattens arcs within the tolerance of the true ellipse arc.
        #[test]
        fn non_uniform_scale_stays_within_tolerance(
            bulge in 0.1..1.0f64, sx in 0.2..5.0f64, sy in 0.2..5.0f64,
        ) {
            prop_assume!((sx - sy).abs() > 1e-3);
            let (a, b) = (Point::new(0.0, 0.0), Point::new(4.0, 0.0));
            let mut p = Pline::new();
            p.add(a.x, a.y, bulge);
            p.add(b.x, b.y, 0.0);
            let xf = Affine::scale(sx, sy);
            let tol = 1e-3;
            let t = transform_pline(&p, &xf, tol);
            prop_assert!(t.iter_vertexes().all(|v| v.bulge == 0.0));
            let arc = Arc::from_bulge(a, b, bulge).unwrap();
            // Every point of the true (transformed) arc lies within tol of the flattened path.
            for i in 0..=64 {
                let q = xf.apply(arc.point_at(i as f64 / 64.0));
                let d = t
                    .iter_segments()
                    .map(|(v1, v2)| seg_distance(q, vertex_point(v1), vertex_point(v2)))
                    .fold(f64::INFINITY, f64::min);
                prop_assert!(d <= tol * 1.01, "{d}");
            }
        }
    }

    fn seg_distance(p: Point, a: Point, b: Point) -> f64 {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        p.distance(Point::new(a.x + t * dx, a.y + t * dy))
    }
}
