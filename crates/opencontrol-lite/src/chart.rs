use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

#[derive(Clone, Copy)]
pub struct ChartColors {
    pub bg: [u8; 4],
    pub grid: [u8; 4],
    pub accent: [u8; 3],
    pub mid_heat: [u8; 3],
    pub peak_heat: [u8; 3],
}

impl ChartColors {
    pub fn theme(dark: bool) -> Self {
        if dark {
            Self {
                bg: [20, 24, 39, 255],
                grid: [42, 50, 76, 120],
                accent: [124, 131, 255],
                mid_heat: [245, 158, 11],
                peak_heat: [244, 63, 94],
            }
        } else {
            Self {
                bg: [255, 255, 255, 255],
                grid: [215, 222, 235, 180],
                accent: [99, 102, 241],
                mid_heat: [217, 119, 6],
                peak_heat: [225, 29, 72],
            }
        }
    }
}

/// Renders a crisp stepped heat-gradient area chart directly into an RGBA buffer.
pub fn render_stepped_chart(
    points: &[(i64, f32)],
    view_start_ms: f64,
    view_end_ms: f64,
    width: u32,
    height: u32,
    max_y: f32,
    colors: ChartColors,
) -> Image {
    let w = width.max(32) as usize;
    let h = height.max(32) as usize;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    let pixels = buf.make_mut_slice();

    for p in pixels.iter_mut() {
        *p = Rgba8Pixel::new(colors.bg[0], colors.bg[1], colors.bg[2], colors.bg[3]);
    }

    // Horizontal grid lines at 0%, 33%, 66%, 100%
    for step in 0..=3 {
        let gy = ((h - 2) as f32 * (1.0 - step as f32 / 3.0)).round() as usize;
        let gy = gy.min(h - 1);
        for x in 0..w {
            blend_px(&mut pixels[gy * w + x], colors.grid);
        }
    }

    if points.is_empty() {
        return Image::from_rgba8(buf);
    }

    let safe_max = max_y.max(1e-3);
    let span = (view_end_ms - view_start_ms).max(1.0);
    let first_point_ts = points.first().map(|p| p.0 as f64).unwrap_or(view_start_ms);

    // Sample stepped Y value for each pixel column
    let mut col_y = vec![h - 1; w];
    let mut idx = 0usize;
    for (x, slot) in col_y.iter_mut().enumerate() {
        let ts = view_start_ms + (x as f64 / (w - 1).max(1) as f64) * span;
        if ts < first_point_ts {
            continue;
        }
        while idx + 1 < points.len() && (points[idx + 1].0 as f64) <= ts {
            idx += 1;
        }
        let frac = (points[idx].1 / safe_max).clamp(0.0, 1.0);
        let y = ((1.0 - frac) * (h - 2) as f32).round() as usize;
        *slot = y.min(h - 1);
    }

    // Fill area + stepped stroke with vertical heat gradient + soft left-edge fade
    for x in 0..w {
        let top_y = col_y[x];
        let prev_y = if x > 0 { col_y[x - 1] } else { top_y };
        let step_min = top_y.min(prev_y);
        let step_max = top_y.max(prev_y);
        let left_fade = (x as f32 / 24.0).clamp(0.0, 1.0);

        // Area fill below top_y
        for y in top_y..h {
            let norm_h = 1.0 - (y as f32 / (h - 1).max(1) as f32);
            let rgb = heat_color(norm_h, colors);
            let alpha = ((0.04 + norm_h * 0.34) * left_fade * 255.0) as u8;
            blend_px(&mut pixels[y * w + x], [rgb[0], rgb[1], rgb[2], alpha]);
        }

        // 2px crisp stroke (including vertical step riser)
        for y in step_min..=step_max {
            let norm_h = 1.0 - (y as f32 / (h - 1).max(1) as f32);
            let rgb = heat_color(norm_h, colors);
            let alpha = (left_fade * 255.0) as u8;
            blend_px(&mut pixels[y * w + x], [rgb[0], rgb[1], rgb[2], alpha]);
            if y + 1 < h {
                blend_px(
                    &mut pixels[(y + 1) * w + x],
                    [rgb[0], rgb[1], rgb[2], (alpha as f32 * 0.65) as u8],
                );
            }
        }
    }

    // Live indicator dot on right edge
    let dot_y = col_y[w - 1];
    let dot_x = w.saturating_sub(3);
    for dy in -2isize..=2 {
        for dx in -2isize..=2 {
            if dx * dx + dy * dy <= 5 {
                let px = (dot_x as isize + dx).clamp(0, w as isize - 1) as usize;
                let py = (dot_y as isize + dy).clamp(0, h as isize - 1) as usize;
                pixels[py * w + px] = Rgba8Pixel::new(
                    colors.accent[0],
                    colors.accent[1],
                    colors.accent[2],
                    255,
                );
            }
        }
    }

    Image::from_rgba8(buf)
}

fn heat_color(norm_h: f32, colors: ChartColors) -> [u8; 3] {
    if norm_h < 0.45 {
        colors.accent
    } else if norm_h < 0.78 {
        let t = (norm_h - 0.45) / 0.33;
        lerp_rgb(colors.accent, colors.mid_heat, t)
    } else {
        let t = ((norm_h - 0.78) / 0.22).clamp(0.0, 1.0);
        lerp_rgb(colors.mid_heat, colors.peak_heat, t)
    }
}

fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t) as u8,
    ]
}

fn blend_px(dst: &mut Rgba8Pixel, src: [u8; 4]) {
    let a = src[3] as f32 / 255.0;
    let inv = 1.0 - a;
    dst.r = (dst.r as f32 * inv + src[0] as f32 * a) as u8;
    dst.g = (dst.g as f32 * inv + src[1] as f32 * a) as u8;
    dst.b = (dst.b as f32 * inv + src[2] as f32 * a) as u8;
    dst.a = 255;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_chart_for_empty_single_and_multi_points() {
        let colors = ChartColors::theme(true);
        let empty = render_stepped_chart(&[], 0.0, 60_000.0, 240, 120, 100.0, colors);
        assert_eq!(empty.size().width, 240);

        let single =
            render_stepped_chart(&[(1000, 42.0)], 0.0, 60_000.0, 240, 120, 100.0, colors);
        assert_eq!(single.size().height, 120);

        let multi = render_stepped_chart(
            &[(1000, 10.0), (2000, 55.0), (3000, 92.0), (4000, 30.0)],
            1000.0,
            4000.0,
            480,
            160,
            100.0,
            colors,
        );
        assert_eq!(multi.size().width, 480);
        assert_eq!(multi.size().height, 160);
    }
}
