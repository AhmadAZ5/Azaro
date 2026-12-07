// Rema's built-in portrait, drawn at 44x52 from soft shapes and shading (MIT, original Azaro art).
// Every shape is a signed distance in pixels, so edges blend smoothly instead of staircasing.
use crate::wardrobe::{BodyKind, CoatKind, GlassesKind, HairColor, HairStyle, MoodKind, OutfitConfig, OutfitKind, PinKind, PORTRAIT_H, PORTRAIT_W};

type Rgb = (u8, u8, u8);
type Grid = Vec<Option<Rgb>>;

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    (f(a.0, b.0), f(a.1, b.1), f(a.2, b.2))
}

fn ell(x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> f32 {
    let d = (((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2)).sqrt();
    (d - 1.0) * rx.min(ry)
}

fn seg(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32, r: f32) -> f32 {
    let (px, py, dx, dy) = (x - ax, y - ay, bx - ax, by - ay);
    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((px - dx * t).powi(2) + (py - dy * t).powi(2)).sqrt() - r
}

fn rbox(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let (qx, qy) = ((x - cx).abs() - hw + r, (y - cy).abs() - hh + r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// Paints one shape. `colour` gets (x, y, depth) where depth is negative inside.
fn paint(g: &mut Grid, alpha: f32, sd: impl Fn(f32, f32) -> f32, colour: impl Fn(f32, f32, f32) -> Rgb) {
    for y in 0..PORTRAIT_H {
        for x in 0..PORTRAIT_W {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let s = sd(fx, fy);
            if s >= 0.5 {
                continue;
            }
            let cov = (0.5 - s).clamp(0.0, 1.0) * alpha;
            let c = colour(fx, fy, s);
            let slot = &mut g[y * PORTRAIT_W + x];
            *slot = match *slot {
                Some(old) => Some(mix(old, c, cov)),
                None if cov >= 0.5 => Some(c),
                None => None,
            };
        }
    }
}

fn flat(c: Rgb) -> impl Fn(f32, f32, f32) -> Rgb {
    move |_, _, _| c
}

fn hair_palette(color: HairColor) -> (Rgb, Rgb, Rgb) {
    match color {
        HairColor::Copper => ((226, 88, 46), (140, 44, 22), (255, 150, 96)),
        HairColor::Auburn => ((170, 44, 34), (96, 22, 18), (222, 96, 70)),
        HairColor::Chestnut => ((136, 80, 52), (80, 42, 26), (190, 128, 90)),
        HairColor::Blonde => ((240, 200, 96), (176, 134, 50), (255, 236, 160)),
        HairColor::Raven => ((46, 50, 66), (20, 22, 32), (110, 120, 150)),
    }
}

pub fn render(cfg: &OutfitConfig, tick: usize, talking: bool) -> Grid {
    let mut g: Grid = vec![None; PORTRAIT_W * PORTRAIT_H];
    let (h_main, h_dark, h_hi) = hair_palette(cfg.hair_color);
    let skin: Rgb = (251, 224, 208);
    let skin_sh: Rgb = (228, 184, 166);
    let skin_dk: Rgb = (196, 146, 130);
    let lip: Rgb = (206, 82, 104);
    let lip_dk: Rgb = (142, 52, 72);
    let lash: Rgb = (30, 18, 18);
    let aqua: Rgb = (0, 241, 231);
    let gold: Rgb = (255, 214, 92);
    let shirt: Rgb = match cfg.outfit {
        OutfitKind::Blouse => (244, 246, 250),
        OutfitKind::Vest => (200, 208, 222),
        OutfitKind::Turtleneck => (226, 214, 232),
    };
    let jacket: Rgb = match cfg.coat {
        CoatKind::Blazer => (44, 50, 66),
        CoatKind::Trench => (150, 118, 86),
        CoatKind::None => shirt,
    };
    let clothed = cfg.body == BodyKind::Clothed;

    let hair = |x: f32, y: f32, s: f32| -> Rgb {
        let depth = mix(h_dark, h_main, (-s / 4.0).clamp(0.0, 1.0).sqrt());
        let strand = ((x * 0.62 + y * 0.28).sin() * 0.5 + 0.5).powi(6);
        mix(depth, h_hi, strand * 0.55 * (-s / 2.0).clamp(0.0, 1.0))
    };
    let (ex_l, ex_r, ey) = (17.6f32, 26.4f32, 21.4f32);

    // Back hair
    match cfg.hair_style {
        HairStyle::Long => {
            paint(&mut g, 1.0, |x, y| ell(x, y, 22.0, 17.0, 13.6, 14.6).min(rbox(x, y, 22.0, 33.0, 13.2, 15.5, 7.0)), hair);
        }
        HairStyle::Ponytail => {
            paint(&mut g, 1.0, |x, y| {
                ell(x, y, 22.0, 17.0, 13.2, 13.6)
                    .min(seg(x, y, 33.0, 14.0, 37.0, 23.0, 3.4))
                    .min(seg(x, y, 37.0, 23.0, 37.5, 34.0, 3.0))
                    .min(seg(x, y, 37.5, 34.0, 34.5, 43.0, 2.2))
            }, hair);
            paint(&mut g, 1.0, |x, y| ell(x, y, 33.4, 14.6, 1.6, 1.6), flat(aqua));
        }
        HairStyle::SideSwept => {
            paint(&mut g, 1.0, |x, y| ell(x, y, 22.0, 17.0, 13.6, 14.2).min(rbox(x, y, 31.0, 31.0, 7.0, 11.0, 5.0)), hair);
        }
    }

    // Neck, shaded under the chin
    paint(&mut g, 1.0, |x, y| rbox(x, y, 22.0, 36.0, 4.5, 6.5, 2.0), |_, y, _| mix(skin_sh, skin, (y - 31.0) / 6.0));

    // Shoulders and outfit
    let vw = |y: f32| 7.6 * (1.0 - (y - 37.0) / 13.5);
    paint(&mut g, 1.0, |x, y| ell(x, y, 22.0, 58.0, 22.0, 21.0), |x, y, s| {
        let dx = (x - 22.0).abs();
        let in_v = y > 37.0 && dx < vw(y);
        let in_edge = y > 37.0 && dx < vw(y) + 2.0;
        let mut c = if !clothed {
            skin
        } else if cfg.coat == CoatKind::None {
            shirt
        } else {
            jacket
        };
        if clothed && cfg.coat != CoatKind::None && in_edge {
            c = shirt;
        }
        if in_v && !(clothed && cfg.outfit == OutfitKind::Turtleneck) {
            c = mix(skin, skin_sh, ((y - 37.0) / 13.5).clamp(0.0, 1.0) * 0.55);
        }
        if clothed && cfg.coat != CoatKind::None && !in_edge && dx > vw(y) + 2.0 && dx < vw(y) + 3.1 && y > 37.0 {
            c = aqua;
        }
        let side = (dx / 22.0).powi(3) * 0.4;
        let c = mix(c, (0, 0, 0), side);
        mix(c, (255, 255, 255), (1.0 + s / 3.0).clamp(0.0, 1.0) * 0.12)
    });
    // Collarbones
    for sign in [-1.0f32, 1.0] {
        paint(&mut g, 0.3, |x, y| seg(x, y, 22.0 + sign * 2.4, 40.6, 22.0 + sign * 7.4, 39.4, 0.55), flat(skin_dk));
    }
    if clothed && cfg.outfit == OutfitKind::Turtleneck {
        paint(&mut g, 1.0, |x, y| rbox(x, y, 22.0, 38.5, 5.8, 3.6, 1.6), |_, y, _| mix(shirt, (190, 176, 198), ((y - 36.0) / 5.0).clamp(0.0, 1.0)));
    }
    if clothed && cfg.coat != CoatKind::None && cfg.pin != PinKind::None {
        let pc = if cfg.pin == PinKind::Yellow { (255, 246, 1) } else { aqua };
        paint(&mut g, 1.0, |x, y| ell(x, y, 31.5, 46.0, 1.5, 1.5), flat(pc));
        paint(&mut g, 0.8, |x, y| ell(x, y, 31.0, 45.5, 0.5, 0.5), flat((255, 255, 255)));
    }

    // Face
    let face = |x: f32, y: f32| ell(x, y, 22.0, 19.5, 9.5, 11.6).min(ell(x, y, 22.0, 24.5, 8.0, 9.4)).min(ell(x, y, 22.0, 22.0, 9.0, 9.6));
    paint(&mut g, 1.0, face, |x, y, s| {
        let edge = mix(skin, skin_sh, (1.0 + s / 2.4).clamp(0.0, 1.0) * 0.8);
        mix(edge, (255, 244, 236), (1.0 - ((x - 22.0).abs() / 9.0 + (y - 18.0).abs() / 9.0)).clamp(0.0, 1.0) * 0.25)
    });
    // Cheek blush, stronger when warm
    let blush_a = if cfg.mood == MoodKind::Warm { 0.3 } else { 0.18 };
    for (cx, cy) in [(15.4f32, 25.2f32), (28.6, 25.2)] {
        for k in [1.0f32, 0.72, 0.46] {
            paint(&mut g, blush_a, |x, y| ell(x, y, cx, cy, 3.6 * k, 2.4 * k), flat((240, 140, 150)));
        }
    }
    // Nose
    paint(&mut g, 0.45, |x, y| ell(x, y, 22.0, 26.6, 1.5, 0.8), flat(skin_dk));
    paint(&mut g, 0.18, |x, y| seg(x, y, 20.3, 22.4, 20.5, 25.6, 0.5), flat(skin_dk));
    paint(&mut g, 0.3, |x, y| ell(x, y, 22.3, 24.6, 0.8, 1.6), flat((255, 246, 240)));

    // Eyes
    let blink = tick % 24;
    let open = match blink {
        0 => 0.25,
        1 => 1.1,
        _ => 1.8,
    };
    for (ex, outer) in [(ex_l, -1.0f32), (ex_r, 1.0)] {
        paint(&mut g, 0.1, |x, y| ell(x, y, ex, ey - 2.2, 3.8, 1.9), flat((196, 110, 150)));
        if open > 1.0 {
            let eye = |x: f32, y: f32| ell(x, y, ex, ey, 3.1, open);
            paint(&mut g, 1.0, eye, |_, y, _| mix((214, 214, 226), (252, 252, 255), (y - (ey - open)) / (open * 1.2)));
            let iris = |x: f32, y: f32| ell(x, y, ex, ey + 0.1, 1.75, 1.75).max(eye(x, y));
            paint(&mut g, 1.0, iris, |_, y, _| mix((14, 70, 92), (70, 200, 206), (y - (ey - 1.9)) / 3.8));
            paint(&mut g, 1.0, |x, y| ell(x, y, ex, ey + 0.1, 0.95, 0.95), flat((8, 16, 22)));
            paint(&mut g, 1.0, |x, y| ell(x, y, ex - 0.8, ey - 0.8, 0.6, 0.6), flat((255, 255, 255)));
            paint(&mut g, 0.8, |x, y| ell(x, y, ex + 0.8, ey + 0.9, 0.35, 0.35), flat((255, 255, 255)));
        }
        // Upper lash line and wing
        paint(&mut g, 1.0, |x, y| {
            let ring = ell(x, y, ex, ey, 3.4, open + 0.9).max(-ell(x, y, ex, ey + 0.9, 2.9, open + 0.1));
            ring.max(y - (ey + 0.5))
        }, flat(lash));
        paint(&mut g, 1.0, |x, y| seg(x, y, ex + outer * 2.9, ey - 0.4, ex + outer * 4.7, ey - 1.8, 0.55), flat(lash));
        if open > 1.0 {
            paint(&mut g, 0.35, |x, y| ell(x, y, ex, ey + 0.2, 3.2, open + 0.7).max(-ell(x, y, ex, ey, 3.0, open)).max(ey + 0.6 - y), flat((120, 70, 76)));
        }
        // Brow
        let low = if cfg.mood == MoodKind::Focused { 1.0 } else { 0.0 };
        let (a, b, c) = (ex - outer * 3.2, ex, ex + outer * 3.2);
        let brow = mix(h_dark, (30, 20, 20), 0.35);
        paint(&mut g, 1.0, |x, y| seg(x, y, a, 17.0 + low * 0.6, b, 15.8 + low, 0.7).min(seg(x, y, b, 15.8 + low, c, 16.8 + low * 1.2, 0.6)), flat(brow));
    }

    // Mouth
    let smile = cfg.mood == MoodKind::Warm;
    let (my, mw) = (30.2f32, if smile { 3.5 } else { 3.1 });
    paint(&mut g, 1.0, |x, y| ell(x, y, 22.0, my - 0.4, mw, 1.0), flat(lip));
    paint(&mut g, 1.0, |x, y| ell(x, y, 22.0, my + 0.9, mw - 0.3, 1.35), |_, y, _| mix((226, 112, 130), lip, (y - (my - 0.4)) / 2.2));
    paint(&mut g, 0.85, |x, y| ell(x, y, 21.6, my + 0.9, 1.3, 0.4), flat((255, 190, 200)));
    if talking && tick % 4 < 2 {
        paint(&mut g, 1.0, |x, y| ell(x, y, 22.0, my + 0.3, mw - 0.6, 1.5), flat((96, 28, 42)));
        paint(&mut g, 1.0, |x, y| ell(x, y, 22.0, my + 1.0, 1.7, 0.7), flat((214, 100, 112)));
    } else if smile {
        paint(&mut g, 0.9, |x, y| seg(x, y, 22.0 - mw, my - 0.9, 22.0 - mw + 1.6, my + 0.2, 0.3).min(seg(x, y, 22.0 + mw - 1.6, my + 0.2, 22.0 + mw, my - 0.9, 0.3)), flat(lip_dk));
        paint(&mut g, 0.8, |x, y| seg(x, y, 20.4, my + 0.2, 23.6, my + 0.2, 0.28), flat(lip_dk));
    } else {
        paint(&mut g, 0.8, |x, y| seg(x, y, 19.2, my + 0.1, 24.8, my + 0.1, 0.28), flat(lip_dk));
    }

    // Front hair: bangs, sheen and side locks
    let fringe = |x: f32| -> f32 {
        if cfg.hair_style == HairStyle::SideSwept { 11.0 + (x - 8.0) * 0.22 } else { 11.8 + ((x - 22.0) / 10.0).powi(2) * 3.6 }
    };
    paint(&mut g, 1.0, |x, y| ell(x, y, 22.0, 17.0, 12.8, 13.0).max(y - fringe(x)), hair);
    if cfg.hair_style != HairStyle::SideSwept {
        paint(&mut g, 0.5, |x, y| seg(x, y, 22.0, 5.5, 22.4, 12.6, 0.4), flat(h_dark));
    }
    paint(&mut g, 0.5, |x, y| seg(x, y, 14.0, 11.5, 22.0, 8.2, 0.9).min(seg(x, y, 22.0, 8.2, 30.0, 11.5, 0.9)), flat(h_hi));
    let long_left = cfg.hair_style == HairStyle::Long;
    let long_right = matches!(cfg.hair_style, HairStyle::Long | HairStyle::SideSwept);
    for (mirror, long) in [(false, long_left), (true, long_right)] {
        let m = |x: f32| if mirror { 44.0 - x } else { x };
        if long {
            paint(&mut g, 1.0, |x, y| {
                let x = m(x);
                seg(x, y, 11.2, 15.0, 10.4, 28.0, 2.5).min(seg(x, y, 10.4, 28.0, 11.8, 42.0, 2.0))
            }, |x, y, s| {
                let c = hair(x, y, s);
                mix(c, h_hi, (((y - 20.0) * 0.5).sin() * 0.5 + 0.5).powi(8) * 0.4)
            });
        } else if cfg.hair_style != HairStyle::SideSwept || !mirror {
            paint(&mut g, 1.0, |x, y| seg(m(x), y, 11.6, 15.0, 11.2, 27.0, 1.9), hair);
        }
    }

    // Earrings
    for x in [13.9f32, 30.1] {
        paint(&mut g, 1.0, |a, b| ell(a, b, x, 27.4, 0.9, 0.9), flat(gold));
        paint(&mut g, 1.0, |a, b| seg(a, b, x, 28.4, x, 30.6, 0.55).min(ell(a, b, x, 31.0, 0.9, 0.9)), flat((255, 226, 130)));
    }

    // Glasses
    if cfg.glasses != GlassesKind::None {
        let gc = if cfg.glasses == GlassesKind::Gold { gold } else { (52, 58, 74) };
        for ex in [ex_l, ex_r] {
            paint(&mut g, 0.1, |x, y| ell(x, y, ex, ey, 4.2, 3.2), flat((255, 255, 255)));
            paint(&mut g, 1.0, |x, y| ell(x, y, ex, ey, 4.3, 3.3).abs() - 0.45, flat(gc));
        }
        paint(&mut g, 1.0, |x, y| seg(x, y, ex_l + 4.3, ey - 0.6, ex_r - 4.3, ey - 0.6, 0.4), flat(gc));
        paint(&mut g, 1.0, |x, y| seg(x, y, ex_l - 4.3, ey - 0.4, 12.6, ey - 0.8, 0.4).min(seg(x, y, ex_r + 4.3, ey - 0.4, 31.4, ey - 0.8, 0.4)), flat(gc));
    }

    g
}
