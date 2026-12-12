use super::{
    Brush, Color, ColorPainter, ColorPalettes, ColorStop, Extend, FontRef, LocationRef,
    MetadataProvider, Painter, Rect, Scene, Transform,
};
use skrifa::raw::types::Point;
use vello::kurbo::Affine;

#[test]
fn a_non_invertible_or_malformed_gradient_rejects_its_paint_form() {
    let font = FontRef::new(smudge_test::COLR_FONT).unwrap();
    let palettes = ColorPalettes::new(&font);
    let palette = palettes.get(0).unwrap();
    let stops = [
        ColorStop {
            offset: 0.0,
            palette_index: 0,
            alpha: 1.0,
        },
        ColorStop {
            offset: 1.0,
            palette_index: 1,
            alpha: 1.0,
        },
    ];
    for (radius, flatten, pass) in [(1.0, false, true), (-1.0, false, false), (1.0, true, false)] {
        let mut painter = Painter {
            scene: Scene::new(),
            outlines: font.outline_glyphs(),
            location: LocationRef::default(),
            foreground: Color::BLACK,
            palette: palette.colors(),
            foreground_used: false,
            valid: true,
            ink: None,
            bounds: Rect::new(0.0, 0.0, 256.0, 256.0),
            transforms: vec![Affine::IDENTITY],
        };
        if flatten {
            painter.push_transform(Transform {
                xx: 1.0,
                yx: 2.0,
                xy: 2.0,
                yy: 4.0,
                dx: 0.0,
                dy: 0.0,
            });
        }
        painter.fill(Brush::RadialGradient {
            c0: Point::new(0.0, 0.0),
            r0: radius,
            c1: Point::new(20.0, 0.0),
            r1: 20.0,
            color_stops: &stops,
            extend: Extend::Pad,
        });
        assert_eq!(painter.valid, pass);
        assert_eq!(!painter.scene.encoding().is_empty(), pass);
    }
}
