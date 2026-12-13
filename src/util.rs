//! Small helpers shared across the application, plus SVG app icon rendering.

pub use navifast_core::util::*;

/// Render the application mark with the established alpha rounding.
pub fn app_icon_rgba(size: usize) -> Vec<u8> {
    if size == 0 {
        return Vec::new();
    }
    let tree = resvg::usvg::Tree::from_data(
        include_bytes!("../packaging/icons/navifast.svg"),
        &Default::default(),
    )
    .expect("bundled SVG");
    let mut bitmap =
        resvg::tiny_skia::Pixmap::new(size as u32, size as u32).expect("icon dimensions");
    let scale = size as f32 / tree.size().width();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut bitmap.as_mut(),
    );
    bitmap
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            crate::color::Srgba::from_rgba_premultiplied(p[0], p[1], p[2], p[3])
                .to_srgba_unmultiplied()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(rgba: &[u8], size: usize, x: usize, y: usize) -> [u8; 4] {
        let index = (y * size + x) * 4;
        [
            rgba[index],
            rgba[index + 1],
            rgba[index + 2],
            rgba[index + 3],
        ]
    }

    #[test]
    fn vinyl_icons_keep_transparency_and_a_distinct_label_at_small_sizes() {
        for size in [16, 24, 32, 64, 128, 256] {
            let icon = app_icon_rgba(size);
            assert_eq!(icon.len(), size * size * 4);
            assert_eq!(pixel(&icon, size, 0, 0)[3], 0);
            let label = pixel(&icon, size, size / 2, size * 19 / 32);
            let record = pixel(&icon, size, size / 4, size / 2);
            assert!(
                label[2] > 150 && label[0] > record[0] + 30,
                "vinyl label at {size}: {label:?}"
            );
            assert!(record[2] > record[0], "blue vinyl at {size}: {record:?}");
        }
        assert_eq!(
            pixel(&app_icon_rgba(128), 128, 64, 64)[3],
            0,
            "spindle hole"
        );
        assert!(app_icon_rgba(0).is_empty());
    }
}
