//! The spectrum and waveform occupy one slot behind the transport controls.
//! Reuse Rune's native GPU instance primitives in that slot's painter order
//! so 60 FPS visualiser updates never rebuild the UI tree.
use super::{State, color};
use crate::settings::PlayerBarVis;
use rune::{
    Compositor,
    compose::Frame,
    render::{Instance, KIND_EFFECT, KIND_GRADIENT, KIND_SEGMENT, KIND_TRIANGLE},
};

pub(super) const MARK: u32 = 1;
#[derive(Default)]
pub(crate) struct Spectrum {
    instances: Vec<Instance>,
    backdrop: Option<super::backdrop::Backdrop>,
    next_frame: Option<std::time::Instant>,
}

#[derive(Clone, Copy)]
struct Mask {
    clip: [f32; 4],
    fade: [u32; 4],
}

fn push_triangle(
    out: &mut Vec<Instance>,
    pts: [[f32; 2]; 3],
    aa_mask: u32,
    fill: [f32; 4],
    mask: Mask,
) {
    let [a, b, c] = pts;
    let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if !cross.is_finite() || cross.abs() < 1e-4 {
        return;
    }
    let (x0, y0) = (a[0].min(b[0]).min(c[0]), a[1].min(b[1]).min(c[1]));
    let (x1, y1) = (a[0].max(b[0]).max(c[0]), a[1].max(b[1]).max(c[1]));
    out.push(Instance {
        rect: [x0, y0, x1 - x0, y1 - y0],
        radii: [a[0], a[1], b[0], b[1]],
        fill,
        border: [0.; 4],
        params: [aa_mask as f32, KIND_TRIANGLE, 0., 1.],
        uv: [c[0], c[1], 0., 0.],
        clip: mask.clip,
        fade: mask.fade,
    });
}

fn push_segment(
    out: &mut Vec<Instance>,
    a: [f32; 2],
    b: [f32; 2],
    half_width: f32,
    fill: [f32; 4],
    mask: Mask,
) {
    let pad = half_width.max(0.5) + 1.0;
    let (x0, y0) = (a[0].min(b[0]) - pad, a[1].min(b[1]) - pad);
    out.push(Instance {
        rect: [x0, y0, a[0].max(b[0]) + pad - x0, a[1].max(b[1]) + pad - y0],
        radii: [a[0], a[1], b[0], b[1]],
        fill,
        border: [0.; 4],
        params: [half_width, KIND_SEGMENT, 1.0, 1.0],
        uv: [0.; 4],
        clip: mask.clip,
        fade: mask.fade,
    });
}

#[allow(clippy::too_many_arguments)]
fn push_waveform(
    out: &mut Vec<Instance>,
    trace: &[f32],
    [x, y, w, h]: [f32; 4],
    scale: f32,
    (low, high): (crate::color::Srgba, crate::color::Srgba),
    strength: f32,
    ink: &impl Fn(crate::color::Srgba) -> [f32; 4],
    mask: Mask,
) {
    let count = trace.len();
    if count < 2 || w <= 0. || h <= 0. {
        return;
    }
    let last = (count - 1) as f32;
    let dx = w / last;
    let y_mid = y + h * 0.5;
    let point = |i: usize, gain: f32| [x + i as f32 * dx, y + h * (0.5 - 0.46 * trace[i] * gain)];

    for i in 0..count - 1 {
        let fill = ink(low
            .lerp_to_gamma(high, i as f32 / last)
            .gamma_multiply(0.14 * strength));
        let p0 = point(i, 1.);
        let p1 = point(i + 1, 1.);
        let m0 = [p0[0], y_mid];
        let m1 = [p1[0], y_mid];
        let s0 = trace[i];
        let s1 = trace[i + 1];
        if (s0 > 0. && s1 < 0.) || (s0 < 0. && s1 > 0.) {
            let t = s0 / (s0 - s1);
            let xm = [p0[0] + t * (p1[0] - p0[0]), y_mid];
            push_triangle(out, [p0, xm, m0], 0b001, fill, mask);
            push_triangle(out, [xm, p1, m1], 0b001, fill, mask);
        } else {
            push_triangle(out, [p0, p1, m1], 0b001, fill, mask);
            push_triangle(out, [p0, m1, m0], 0b010, fill, mask);
        }
    }

    for start in (0..count - 1).step_by(8) {
        let end = (start + 8).min(count - 1);
        let base = low.lerp_to_gamma(high, (start + end) as f32 / (2. * last));
        let shadow = ink(base.gamma_multiply(0.18));
        let hw_shadow = 0.5 * scale;
        let mut prev = point(start, -0.6);
        for i in start + 1..=end {
            let next = point(i, -0.6);
            push_segment(out, prev, next, hw_shadow, shadow, mask);
            prev = next;
        }
        for (width, alpha) in crate::ui::player_bar::WAVE_LAYERS {
            let fill = ink(base.gamma_multiply(alpha));
            let hw = width * scale * 0.5;
            let mut prev = point(start, 1.);
            for i in start + 1..=end {
                let next = point(i, 1.);
                push_segment(out, prev, next, hw, fill, mask);
                prev = next;
            }
        }
    }
}

impl Compositor<State> for Spectrum {
    fn render(&mut self, f: &mut Frame<'_, State>) {
        self.next_frame = None;
        if !f.rt.state.app.connected && !f.rt.state.app.restoring_login {
            super::backdrop::Backdrop::draw(&mut self.backdrop, f);
            return;
        }
        if f.rt.state.app.connected && self.backdrop.is_some() {
            self.backdrop = None;
        }
        let Some(index) =
            f.rt.instances
                .iter()
                .position(|i| i.params[1] == KIND_EFFECT && i.border[0] == MARK as f32)
        else {
            f.draw_ui();
            return;
        };
        let slot = f.rt.instances[index];
        let s = &f.rt.state;
        let mode = s.app.presentation.settings.player_bar_vis;
        let sounding = !s.app.transport.paused && s.app.transport.song().is_some();
        let moving = match mode {
            PlayerBarVis::Spectrum => sounding || !s.analyser.settled(),
            PlayerBarVis::Waveform => sounding && s.trace.len() >= 2,
            PlayerBarVis::Off => false,
        };
        if !moving {
            f.draw_ui();
            return;
        }
        // While this frame is still current Rune can rest. At the visualiser's
        // deadline, its timer asks the compositor for the next sampled frame.
        self.next_frame = s.visual_deadline();
        let p = s.palette(f.rt.env().system_dark);
        let tint = s.playing_tint(p).unwrap_or(p.accent);
        let palette = crate::ui::player_bar::vis_colours(tint, p.dark);
        let scale = slot.params[3];
        let [x, y, w, h] = slot.rect;
        let srgb = f.srgb_blend();
        let ink = |c: crate::color::Srgba| {
            if srgb {
                // Srgba already stores premultiplied sRGB, the native surface format.
                c.to_array().map(|channel| f32::from(channel) / 255.)
            } else {
                color(c).premul(1.)
            }
        };
        let strength = if p.dark { 1. } else { 1.5 };
        self.instances.clear();
        self.instances.extend_from_slice(&f.rt.instances[..index]);
        match mode {
            PlayerBarVis::Spectrum => {
                let bounds = [0., 0., w / scale, h / scale];
                crate::ui::player_bar::spectrum_quads(
                    bounds,
                    s.analyser.levels(),
                    &s.analyser.peaks(),
                    palette,
                    strength,
                    |rect, top, bottom| {
                        self.instances.push(Instance {
                            rect: [
                                x + rect[0] * scale,
                                y + rect[1] * scale,
                                rect[2] * scale,
                                rect[3] * scale,
                            ],
                            radii: [0.; 4],
                            fill: ink(top),
                            border: [0.; 4],
                            uv: ink(bottom),
                            params: [0., KIND_GRADIENT, 0., 1.],
                            clip: slot.clip,
                            fade: slot.fade,
                        });
                    },
                );
            }
            PlayerBarVis::Waveform => {
                push_waveform(
                    &mut self.instances,
                    &s.trace,
                    slot.rect,
                    scale,
                    palette,
                    strength,
                    &ink,
                    Mask {
                        clip: slot.clip,
                        fade: slot.fade,
                    },
                );
            }
            PlayerBarVis::Off => {}
        }
        self.instances
            .extend_from_slice(&f.rt.instances[index + 1..]);
        f.ui.prepare(
            f.device,
            f.queue,
            &mut f.rt.text.atlas,
            &self.instances,
            f.size,
        );
        f.ui.draw(f.encoder, f.target, f.rt.clear_color());
    }
    fn animating(&self) -> bool {
        self.next_frame
            .is_some_and(|deadline| std::time::Instant::now() >= deadline)
    }
    fn release_gpu(&mut self) {
        self.backdrop = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn scene_rests_between_analyser_frames() {
        let mut spectrum = Spectrum::default();
        assert!(!spectrum.animating());
        spectrum.next_frame = Some(Instant::now() + Duration::from_secs(1));
        assert!(!spectrum.animating());
        spectrum.next_frame = Some(Instant::now());
        assert!(spectrum.animating());
    }

    #[test]
    fn waveform_emits_triangles_and_segments_without_degenerate_geometry() {
        let mut out = Vec::new();
        let trace = [0.0, 0.5, -0.5, 0.25, 0.0];
        let c = crate::color::Srgba::from_rgb(30, 215, 96);
        let ink = |s: crate::color::Srgba| s.to_array().map(|ch| f32::from(ch) / 255.);
        push_waveform(
            &mut out,
            &trace,
            [0., 0., 400., 88.],
            2.,
            (c, c),
            1.,
            &ink,
            Mask {
                clip: [0., 0., 400., 88.],
                fade: [0; 4],
            },
        );
        let tris = out.iter().filter(|i| i.params[1] == KIND_TRIANGLE).count();
        let segs = out.iter().filter(|i| i.params[1] == KIND_SEGMENT).count();
        assert!(tris >= 4, "expected fill triangles, got {tris}");
        assert_eq!(segs, 4 * 4, "4 spans * (shadow + 3 wave layers)");
    }
}
