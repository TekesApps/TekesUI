//! Headless GPU verification for continuous G2 squircle (`n = 4` superellipse)
//! corners vs circular corners.

use tekes_ui_render::Renderer;
use tekes_ui_scene::{CornerCurve, GlyphAtlas, Quad, Rect, Scene};
use tekes_ui_tokens::Rgba;

fn px(data: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [data[idx], data[idx + 1], data[idx + 2], data[idx + 3]]
}

fn assert_px_near(actual: [u8; 4], expected: [u8; 4], tol: u8, label: &str) {
    for c in 0..4 {
        assert!(
            actual[c].abs_diff(expected[c]) <= tol,
            "{label}: channel {c} expected {expected:?}, got {actual:?} (tol {tol})"
        );
    }
}

#[test]
fn squircle_corners_match_n4_superellipse_and_keep_outer_corners_clear() {
    let mut renderer = Renderer::new_headless().expect("actual GPU required");
    let fill = Rgba::rgb8(40, 140, 230);
    let expected_fill = [40, 140, 230, 255];
    let rect = Rect::new(0.0, 0.0, 96.0, 96.0);
    let r = 24.0;

    for scale in [1.0_f32, 2.0_f32] {
        let size = ((96.0 * scale) as u32, (96.0 * scale) as u32);
        let (w, h) = size;

        let mut circular_scene = Scene::new();
        circular_scene.push_quad(
            Quad::new(rect, fill)
                .with_corner_radius(r)
                .with_corner_curve(CornerCurve::Circular),
        );
        let circular_img = renderer
            .render_to_rgba8(
                &circular_scene,
                &mut GlyphAtlas::default(),
                size,
                scale,
                Rgba::new(0.0, 0.0, 0.0, 0.0),
            )
            .unwrap();

        let mut continuous_scene = Scene::new();
        continuous_scene.push_quad(
            Quad::new(rect, fill)
                .with_corner_radius(r)
                .with_corner_curve(CornerCurve::Continuous),
        );
        let continuous_img = renderer
            .render_to_rgba8(
                &continuous_scene,
                &mut GlyphAtlas::default(),
                size,
                scale,
                Rgba::new(0.0, 0.0, 0.0, 0.0),
            )
            .unwrap();

        // Outer box corners stay completely transparent for both curves.
        for (cx, cy) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert_eq!(
                px(&circular_img, w, cx, cy)[3],
                0,
                "scale={scale}: circular outer corner ({cx}, {cy}) must be transparent"
            );
            assert_eq!(
                px(&continuous_img, w, cx, cy)[3],
                0,
                "scale={scale}: continuous outer corner ({cx}, {cy}) must be transparent"
            );
        }

        // Interior center and straight edge midpoint remain opaque fill for both.
        assert_px_near(
            px(&circular_img, w, w / 2, h / 2),
            expected_fill,
            1,
            "circular center",
        );
        assert_px_near(
            px(&continuous_img, w, w / 2, h / 2),
            expected_fill,
            1,
            "continuous center",
        );
        assert_px_near(
            px(&continuous_img, w, w / 2, 0),
            expected_fill,
            1,
            "continuous straight top edge",
        );

        // 45-degree diagonal corner sample: center + half - r + 0.78 * r.
        // Circular boundary is at 0.7071 * r (< 0.78 * r), so outside (alpha == 0).
        // n=4 squircle boundary is at 0.5^(1/4) * r = 0.8409 * r (> 0.78 * r), so inside (alpha > 200).
        let center_px = 48.0 * scale;
        let half_px = 48.0 * scale;
        let r_px = r * scale;
        let diag = (center_px + half_px - r_px + 0.78 * r_px) as u32;

        for (sx, sy) in [
            (diag, diag),
            (w - 1 - diag, diag),
            (diag, h - 1 - diag),
            (w - 1 - diag, h - 1 - diag),
        ] {
            let circ_px = px(&circular_img, w, sx, sy);
            assert_eq!(
                circ_px[3], 0,
                "scale={scale}: circular 45-deg sample ({sx}, {sy}) must be outside, got {circ_px:?}"
            );

            let sq_px = px(&continuous_img, w, sx, sy);
            assert!(
                sq_px[3] > 200,
                "scale={scale}: continuous squircle 45-deg sample ({sx}, {sy}) must be inside (alpha > 200), got {sq_px:?}"
            );
        }
    }
}

#[test]
fn bordered_continuous_squircle_renders_clean_fill_ring_and_transparent_corners() {
    let mut renderer = Renderer::new_headless().expect("actual GPU required");
    let fill = Rgba::rgb8(30, 120, 220);
    let border = Rgba::rgb8(240, 80, 40);
    let expected_fill = [30, 120, 220, 255];
    let expected_border = [240, 80, 40, 255];
    let rect = Rect::new(0.0, 0.0, 96.0, 96.0);
    let r = 24.0;
    let border_width = 2.0;

    for (scale, corner_ring_px) in [(1.0_f32, 91_u32), (2.0_f32, 182_u32)] {
        let size = ((96.0 * scale) as u32, (96.0 * scale) as u32);
        let (w, h) = size;

        let mut scene = Scene::new();
        scene.push_quad(
            Quad::new(rect, fill)
                .with_corner_radius(r)
                .with_corner_curve(CornerCurve::Continuous)
                .with_border(border_width, border),
        );
        let img = renderer
            .render_to_rgba8(
                &scene,
                &mut GlyphAtlas::default(),
                size,
                scale,
                Rgba::new(0.0, 0.0, 0.0, 0.0),
            )
            .unwrap();

        // Outer box corners stay transparent.
        for (cx, cy) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert_eq!(
                px(&img, w, cx, cy)[3],
                0,
                "scale={scale}: bordered squircle corner ({cx}, {cy}) must be transparent"
            );
        }

        // Interior center and straight interior pixel inside border use fill color.
        assert_px_near(
            px(&img, w, w / 2, h / 2),
            expected_fill,
            1,
            "bordered squircle center",
        );
        assert_px_near(
            px(&img, w, w / 2, (border_width * scale) as u32),
            expected_fill,
            1,
            "bordered squircle inside top border",
        );

        // Straight edge border ring and 45-degree diagonal corner border ring use border color.
        assert_px_near(
            px(&img, w, w / 2, 0),
            expected_border,
            1,
            "bordered squircle top border ring",
        );
        assert_px_near(
            px(&img, w, corner_ring_px, corner_ring_px),
            expected_border,
            1,
            "bordered squircle diagonal corner ring",
        );

        // Smooth AA edge pixels exist and all pixels obey premultiplied alpha bounds.
        let mut aa_pixels = 0_usize;
        for pixel in img.chunks_exact(4) {
            let [pr, pg, pb, pa] = [pixel[0], pixel[1], pixel[2], pixel[3]];
            assert!(
                pr <= pa && pg <= pa && pb <= pa,
                "invalid premultiplied pixel {pixel:?} at scale={scale}"
            );
            if pa > 0 && pa < 255 {
                aa_pixels += 1;
            }
        }
        assert!(
            aa_pixels > 0,
            "scale={scale}: expected smooth antialiased squircle edge pixels"
        );
    }
}
