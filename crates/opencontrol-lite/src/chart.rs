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
    #[cfg(test)]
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

#[derive(Default)]
pub struct ChartOverlay<'a> {
    pub pin_timestamps_ms: &'a [i64],
    pub hover_x_frac: Option<f32>,
    pub inspected_ts_ms: Option<f64>,
}

/// Renders an anti-aliased, heat-gradient area chart directly into an RGBA buffer.
/// Uses precomputed per-row LUTs and integer alpha blending for minimal CPU overhead.
pub fn render_stepped_chart(
    points: &[(i64, f32)],
    view_start_ms: f64,
    view_end_ms: f64,
    width: u32,
    height: u32,
    max_y: f32,
    colors: ChartColors,
    overlay: &ChartOverlay<'_>,
) -> Image {
    let w = width.max(32) as usize;
    let h = height.max(32) as usize;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    let pixels = buf.make_mut_slice();

    let bg_px = Rgba8Pixel::new(colors.bg[0], colors.bg[1], colors.bg[2], colors.bg[3]);
    pixels.fill(bg_px);

    // Horizontal grid lines at 0%, 33%, 66%, 100%
    for step in 0..=3 {
        let gy = (((h - 2) as f32 * (1.0 - step as f32 / 3.0)).round() as usize).min(h - 1);
        let row_start = gy * w;
        for p in &mut pixels[row_start..row_start + w] {
            blend_px_u8(p, colors.grid[0], colors.grid[1], colors.grid[2], colors.grid[3] as u16);
        }
    }

    if points.is_empty() {
        return Image::from_rgba8(buf);
    }

    // Precompute per-row heat RGB and base fill alpha (0..255) once per frame.
    let mut row_rgb = Vec::with_capacity(h);
    let mut row_fill_a = Vec::with_capacity(h);
    let h_denom = (h - 1).max(1) as f32;
    for y in 0..h {
        let norm_h = 1.0 - (y as f32 / h_denom);
        row_rgb.push(heat_color(norm_h, colors));
        row_fill_a.push(((0.04 + norm_h * 0.34) * 255.0).round() as u16);
    }

    let safe_max = max_y.max(1e-3);
    let span = (view_end_ms - view_start_ms).max(1.0);
    let first_point_ts = points.first().map(|p| p.0 as f64).unwrap_or(view_start_ms);
    let max_y_px = (h - 2) as f32;

    // Sample smooth floating-point Y coordinate per column (linear interpolation for
    // contiguous 1s samples <= 2500ms apart, stepped hold across larger gaps).
    let mut col_y_f = vec![max_y_px; w];
    let mut col_has_data = vec![false; w];
    let mut idx = 0usize;
    let w_denom = (w - 1).max(1) as f64;

    for x in 0..w {
        let ts = view_start_ms + (x as f64 / w_denom) * span;
        if ts < first_point_ts {
            continue;
        }
        while idx + 1 < points.len() && (points[idx + 1].0 as f64) <= ts {
            idx += 1;
        }
        let val = if idx + 1 < points.len() {
            let t0 = points[idx].0 as f64;
            let t1 = points[idx + 1].0 as f64;
            let dt = t1 - t0;
            if dt > 0.0 && dt <= 2500.0 {
                let t = ((ts - t0) / dt).clamp(0.0, 1.0) as f32;
                points[idx].1 + (points[idx + 1].1 - points[idx].1) * t
            } else {
                points[idx].1
            }
        } else {
            points[idx].1
        };
        let frac = (val / safe_max).clamp(0.0, 1.0);
        col_y_f[x] = ((1.0 - frac) * max_y_px).clamp(0.5, max_y_px);
        col_has_data[x] = true;
    }

    // Fill area + sub-pixel anti-aliased stroke
    for x in 0..w {
        if !col_has_data[x] {
            continue;
        }
        let y_f = col_y_f[x];
        let prev_y_f = if x > 0 && col_has_data[x - 1] {
            col_y_f[x - 1]
        } else {
            y_f
        };

        // 24px soft left-edge fade (fixed-point 0..256)
        let left_fade_256 = ((x.min(24) * 256) / 24) as u16;
        let fill_start = (y_f.floor() as usize + 1).min(h);

        for y in fill_start..h {
            let rgb = row_rgb[y];
            let alpha = (row_fill_a[y] * left_fade_256) >> 8;
            if alpha > 0 {
                blend_px_u8(&mut pixels[y * w + x], rgb[0], rgb[1], rgb[2], alpha);
            }
        }

        // Anti-aliased 2px stroke at y_f (plus vertical connector if steep jump)
        let y_min = y_f.min(prev_y_f);
        let y_max = y_f.max(prev_y_f);
        if y_max - y_min > 1.2 {
            let lo = (y_min.floor() as usize).min(h - 1);
            let hi = (y_max.ceil() as usize).min(h - 1);
            for y in lo..=hi {
                let rgb = row_rgb[y];
                let alpha = (230 * left_fade_256) >> 8;
                blend_px_u8(&mut pixels[y * w + x], rgb[0], rgb[1], rgb[2], alpha);
            }
        } else {
            let y0 = (y_f.floor() as usize).min(h - 1);
            let frac = y_f - (y0 as f32);
            let a0 = (((1.0 - frac) * 255.0).round() as u16 * left_fade_256) >> 8;
            let a1 = (255 * left_fade_256) >> 8;
            let a2 = ((frac * 200.0).round() as u16 * left_fade_256) >> 8;

            let rgb0 = row_rgb[y0];
            blend_px_u8(&mut pixels[y0 * w + x], rgb0[0], rgb0[1], rgb0[2], a0);
            if y0 + 1 < h {
                let rgb1 = row_rgb[y0 + 1];
                blend_px_u8(&mut pixels[(y0 + 1) * w + x], rgb1[0], rgb1[1], rgb1[2], a1);
            }
            if y0 + 2 < h && a2 > 0 {
                let rgb2 = row_rgb[y0 + 2];
                blend_px_u8(&mut pixels[(y0 + 2) * w + x], rgb2[0], rgb2[1], rgb2[2], a2);
            }
        }
    }

    // Timeline Pin markers (amber vertical line + top diamond)
    for &pin_ts in overlay.pin_timestamps_ms {
        let pin_f = pin_ts as f64;
        if pin_f < view_start_ms || pin_f > view_end_ms {
            continue;
        }
        let px = (((pin_f - view_start_ms) / span) * w_denom).round() as usize;
        if px < w {
            for y in 4..h {
                blend_px_u8(&mut pixels[y * w + px], 0xF5, 0x9E, 0x0B, 175);
            }
            for dy in -2isize..=2 {
                for dx in -2isize..=2 {
                    if dx.abs() + dy.abs() <= 2 {
                        let gx = (px as isize + dx).clamp(0, w as isize - 1) as usize;
                        let gy = (4 + dy).clamp(0, h as isize - 1) as usize;
                        pixels[gy * w + gx] = Rgba8Pixel::new(0xF5, 0x9E, 0x0B, 255);
                    }
                }
            }
        }
    }

    // Inspected moment vertical scrub line
    if let Some(insp_ts) = overlay.inspected_ts_ms
        && insp_ts >= view_start_ms
        && insp_ts <= view_end_ms
    {
        let ix = (((insp_ts - view_start_ms) / span) * w_denom).round() as usize;
        if ix < w {
            for y in 0..h {
                blend_px_u8(
                    &mut pixels[y * w + ix],
                    colors.accent[0],
                    colors.accent[1],
                    colors.accent[2],
                    235,
                );
                if ix + 1 < w {
                    blend_px_u8(
                        &mut pixels[y * w + ix + 1],
                        colors.accent[0],
                        colors.accent[1],
                        colors.accent[2],
                        120,
                    );
                }
            }
        }
    }

    // Hover crosshair
    if let Some(hx_frac) = overlay.hover_x_frac {
        let hx = (hx_frac.clamp(0.0, 1.0) * (w - 1) as f32).round() as usize;
        if hx < w {
            for y in (0..h).step_by(2) {
                blend_px_u8(&mut pixels[y * w + hx], 226, 232, 240, 150);
            }
        }
    }

    // Live indicator dot on right edge
    if col_has_data[w - 1] {
        let dot_y = col_y_f[w - 1].round() as isize;
        let dot_x = w.saturating_sub(3) as isize;
        for dy in -2isize..=2 {
            for dx in -2isize..=2 {
                if dx * dx + dy * dy <= 5 {
                    let px = (dot_x + dx).clamp(0, w as isize - 1) as usize;
                    let py = (dot_y + dy).clamp(0, h as isize - 1) as usize;
                    pixels[py * w + px] = Rgba8Pixel::new(
                        colors.accent[0],
                        colors.accent[1],
                        colors.accent[2],
                        255,
                    );
                }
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

#[inline(always)]
fn blend_px_u8(dst: &mut Rgba8Pixel, sr: u8, sg: u8, sb: u8, alpha: u16) {
    let a = alpha.min(255);
    let inv = 255 - a;
    dst.r = ((dst.r as u16 * inv + sr as u16 * a) >> 8) as u8;
    dst.g = ((dst.g as u16 * inv + sg as u16 * a) >> 8) as u8;
    dst.b = ((dst.b as u16 * inv + sb as u16 * a) >> 8) as u8;
    dst.a = 255;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_chart_for_empty_single_and_multi_points() {
        let colors = ChartColors::theme(true);
        let none = ChartOverlay::default();
        let empty = render_stepped_chart(&[], 0.0, 60_000.0, 240, 120, 100.0, colors, &none);
        assert_eq!(empty.size().width, 240);

        let single = render_stepped_chart(
            &[(1000, 42.0)],
            0.0,
            60_000.0,
            240,
            120,
            100.0,
            colors,
            &none,
        );
        assert_eq!(single.size().height, 120);

        let pins = [2000, 3000];
        let overlay = ChartOverlay {
            pin_timestamps_ms: &pins,
            hover_x_frac: Some(0.5),
            inspected_ts_ms: Some(2500.0),
        };
        let multi = render_stepped_chart(
            &[(1000, 10.0), (2000, 55.0), (3000, 92.0), (4000, 30.0)],
            1000.0,
            4000.0,
            480,
            160,
            100.0,
            colors,
            &overlay,
        );
        assert_eq!(multi.size().width, 480);
        assert_eq!(multi.size().height, 160);

        // Steep jump + gap
        let gap = render_stepped_chart(
            &[(0, 5.0), (10_000, 95.0), (11_000, 12.0)],
            0.0,
            15_000.0,
            320,
            100,
            100.0,
            ChartColors::theme(false),
            &none,
        );
        assert_eq!(gap.size().width, 320);
    }
}
