// Modified for godspeed: paint transform. This whole file is new.

use crate::{BoxShadow, Bounds, Pixels, Point, point, size};

/// A uniform scale then a shift, from an element's own space to the space it is drawn in:
/// a point `p` draws at `p * scale + offset`.
///
/// Like a CSS `transform`, it leaves layout, hitboxes and the positions listeners see in the
/// element's own space. The window applies it only when it paints, hit tests, hands a mouse event
/// to a listener, and at the edges where positions leave GPUI (the IME's caret, tooltips).
/// Set one with [`crate::Window::with_paint_transform`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintTransform {
    /// How much bigger the element draws. Must be above zero.
    pub scale: f32,
    /// Where the element's origin draws.
    pub offset: Point<Pixels>,
}

impl Default for PaintTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl PaintTransform {
    /// Draws everything where it is.
    pub const IDENTITY: Self = Self {
        scale: 1.,
        offset: Point {
            x: Pixels::ZERO,
            y: Pixels::ZERO,
        },
    };

    /// Scales by `scale` about `origin`, which stays where it is.
    pub fn about(scale: f32, origin: Point<Pixels>) -> Self {
        Self {
            scale,
            offset: point(origin.x * (1. - scale), origin.y * (1. - scale)),
        }
    }

    /// This transform followed by `outer`.
    pub fn then(self, outer: Self) -> Self {
        Self {
            scale: self.scale * outer.scale,
            offset: outer.apply(self.offset),
        }
    }

    /// Whether it draws everything where it is.
    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }

    /// Where `p` of the element's space draws.
    pub fn apply(&self, p: Point<Pixels>) -> Point<Pixels> {
        point(p.x * self.scale + self.offset.x, p.y * self.scale + self.offset.y)
    }

    /// The point of the element's space that draws at `p`.
    pub fn unapply(&self, p: Point<Pixels>) -> Point<Pixels> {
        point(
            (p.x - self.offset.x) / self.scale,
            (p.y - self.offset.y) / self.scale,
        )
    }

    /// A length of the element's space as drawn.
    pub fn len(&self, length: Pixels) -> Pixels {
        length * self.scale
    }

    /// Where `bounds` of the element's space draw.
    pub fn apply_bounds(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        Bounds {
            origin: self.apply(bounds.origin),
            size: size(self.len(bounds.size.width), self.len(bounds.size.height)),
        }
    }

    /// The bounds of the element's space that draw at `bounds`.
    pub fn unapply_bounds(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        Bounds {
            origin: self.unapply(bounds.origin),
            size: size(
                bounds.size.width / self.scale,
                bounds.size.height / self.scale,
            ),
        }
    }

    /// `shadow` with its lengths as drawn.
    pub(crate) fn shadow(&self, shadow: &BoxShadow) -> BoxShadow {
        BoxShadow {
            offset: point(self.len(shadow.offset.x), self.len(shadow.offset.y)),
            blur_radius: self.len(shadow.blur_radius),
            spread_radius: self.len(shadow.spread_radius),
            ..shadow.clone()
        }
    }

    /// The scale glyphs and icons rasterize at for this transform, and the small stretch left
    /// over. Raster scales are steps of 2^(1/8), so a pinch through every scale between 1x and
    /// 4x rasterizes each glyph at most 17 times, while the stretch stays within 4.5%.
    pub(crate) fn raster_step(&self) -> (f32, f32) {
        if self.scale == 1. {
            return (1., 1.);
        }
        let raster = ((self.scale.log2() * 8.).round() / 8.).exp2();
        (raster, self.scale / raster)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::px;

    #[test]
    fn maps_points_and_bounds_both_ways() {
        let t = PaintTransform::about(2., point(px(10.), px(20.)));
        assert_eq!(t.apply(point(px(10.), px(20.))), point(px(10.), px(20.)));
        assert_eq!(t.apply(point(px(15.), px(20.))), point(px(20.), px(20.)));
        assert_eq!(t.unapply(t.apply(point(px(3.), px(-7.)))), point(px(3.), px(-7.)));
        let b = Bounds::new(point(px(12.), px(22.)), size(px(4.), px(6.)));
        assert_eq!(
            t.apply_bounds(b),
            Bounds::new(point(px(14.), px(24.)), size(px(8.), px(12.)))
        );
        assert_eq!(t.unapply_bounds(t.apply_bounds(b)), b);
    }

    #[test]
    fn composes_inner_then_outer() {
        let inner = PaintTransform {
            scale: 2.,
            offset: point(px(5.), px(0.)),
        };
        let outer = PaintTransform {
            scale: 3.,
            offset: point(px(0.), px(1.)),
        };
        let p = point(px(1.), px(1.));
        assert_eq!(inner.then(outer).apply(p), outer.apply(inner.apply(p)));
        assert!(PaintTransform::IDENTITY.then(PaintTransform::IDENTITY).is_identity());
    }

    #[test]
    fn rasterizes_on_steps_and_stretches_the_rest() {
        assert_eq!(PaintTransform::IDENTITY.raster_step(), (1., 1.));
        let at = |scale| PaintTransform { scale, offset: Point::default() }.raster_step();
        assert_eq!(at(2.), (2., 1.));
        assert_eq!(at(4.), (4., 1.));
        let (raster, stretch) = at(1.5);
        assert!((raster * stretch - 1.5).abs() < 1e-5);
        assert!((0.955..=1.045).contains(&stretch), "stretch {stretch}");
    }
}
