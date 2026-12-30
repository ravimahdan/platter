//! Giving the folder of any icon theme another colour, while its shading, its
//! emblem and everything that is not in the colour of the folder stay as the
//! theme drew them.
//!
//! Done in OKLab, where the same step looks the same in every colour.

use super::desktop::Rgb;

type Lab = [f32; 3];

fn lab(c: Rgb) -> Lab {
    let [r, g, b] = c.map(|v| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn linear([l, a, b]: Lab) -> [f32; 3] {
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
        -1.268_438 * x + 2.609_757_4 * y - 0.341_319_38 * z,
        -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z,
    ]
}

/// A colour no screen can show gets paler until one can. Cutting it off
/// instead would give it another hue.
fn rgb([l, a, b]: Lab) -> Rgb {
    let mut v = linear([l, a, b]);
    let out = |v: &[f32; 3]| v.iter().any(|v| !(-0.002..=1.002).contains(v));
    if out(&v) {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..7 {
            let k = (lo + hi) / 2.0;
            if out(&linear([l, a * k, b * k])) { hi = k } else { lo = k }
        }
        v = linear([l, a * lo, b * lo]);
    }
    v.map(|v| {
        let v = v.clamp(0.0, 1.0);
        ((if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
    })
}

/// 0 up to `from`, 1 from `to` on, and no hard edge in between.
fn ease(v: f32, from: f32, to: f32) -> f32 {
    let k = ((v - from) / (to - from)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// The colour most of the icon has. `None` in place of a hue if it is grey.
struct Main {
    light: f32,
    chroma: f32,
    /// Direction of the hue, of length 1.
    hue: Option<(f32, f32)>,
}

fn main_colour(px: &[u8], labs: &mut impl FnMut(Rgb) -> Lab) -> Option<Main> {
    const BINS: usize = 36;
    let bin = |a: f32, b: f32| ((b.atan2(a) / std::f32::consts::TAU).rem_euclid(1.0) * BINS as f32) as usize % BINS;
    let (mut hues, mut lights) = ([0.0f32; BINS], [0.0f32; 51]);
    let (mut all, mut coloured) = (0.0, 0.0);
    // A large icon says no more about its colour than a small one.
    let step = (px.len() / 4 / 16_384).max(1);
    let solid = || px.as_chunks::<4>().0.iter().step_by(step).filter(|p| p[3] > 127);
    for p in solid() {
        let [l, a, b] = labs([p[0], p[1], p[2]]);
        let c = a.hypot(b);
        all += 1.0;
        lights[(l.clamp(0.0, 1.0) * 50.0) as usize] += 1.0;
        if c > 0.035 {
            coloured += 1.0;
            hues[bin(a, b)] += c;
        }
    }
    if all == 0.0 {
        return None;
    }
    if coloured < all * 0.12 {
        let most = (0..lights.len()).max_by(|a, b| lights[*a].total_cmp(&lights[*b]))?;
        return Some(Main { light: most as f32 / 50.0, chroma: 0.0, hue: None });
    }
    // The strongest hue together with its neighbours, as shades of one colour
    // spread a little.
    let near = |i: usize| hues[(i + BINS - 1) % BINS] + hues[i] + hues[(i + 1) % BINS];
    let top = (0..BINS).max_by(|a, b| near(*a).total_cmp(&near(*b)))?;
    let (mut n, mut sl, mut sa, mut sb) = (0.0, 0.0, 0.0, 0.0);
    for p in solid() {
        let [l, a, b] = labs([p[0], p[1], p[2]]);
        let away = (bin(a, b) + BINS - top) % BINS;
        if a.hypot(b) > 0.035 && (away <= 1 || away == BINS - 1) {
            (n, sl, sa, sb) = (n + 1.0, sl + l, sa + a, sb + b);
        }
    }
    let (a, b) = (sa / n, sb / n);
    let chroma = a.hypot(b);
    Some(Main { light: sl / n, chroma, hue: Some((a / chroma, b / chroma)) })
}

/// Change the main colour of a picture (`rgba`, not premultiplied) to `to`.
pub fn tint(px: &mut [u8], to: Rgb) {
    // Icons have large areas of one colour.
    let mut last = ([0; 3], lab([0; 3]));
    let mut labs = move |c: Rgb| {
        if last.0 != c {
            last = (c, lab(c));
        }
        last.1
    };
    let Some(main) = main_colour(px, &mut labs) else { return };
    let [tl, ta, tb] = lab(to);
    let change = |c: Rgb, [l, a, b]: Lab| -> Rgb {
        let chroma = a.hypot(b);
        let Some((ha, hb)) = main.hue else {
            // A grey folder: what has about its shade takes the colour, while
            // white and black on it stay.
            let k = 1.0 - ease((l - main.light).abs(), 0.10, 0.26);
            let k = k * (1.0 - ease(chroma, 0.03, 0.08));
            return if k == 0.0 { c } else { rgb([l + (tl - main.light) * k, a + ta * k, b + tb * k]) };
        };
        if chroma < 0.004 {
            return c;
        }
        // How far this hue is from the main one, as a cosine: another colour,
        // such as a red heart on a blue folder, is left alone.
        let like = ease((a * ha + b * hb) / chroma, 0.45, 0.80);
        if like == 0.0 {
            return c;
        }
        // Move the main colour onto the new one, and everything near it along
        // with it. Shades between two hues come closer together, or a folder
        // from blue to green would become one from blue to purple.
        let share = chroma / main.chroma;
        let turn = (b * ha - a * hb).atan2(a * ha + b * hb) * 0.3;
        let (co, si) = (turn.cos() * share.min(1.25), turn.sin() * share.min(1.25));
        let moved = [l + (tl - main.light) * share.min(1.0), ta * co - tb * si, ta * si + tb * co];
        rgb([l + (moved[0] - l) * like, a + (moved[1] - a) * like, b + (moved[2] - b) * like])
    };
    let mut done = ([0u8; 3], change([0; 3], labs([0; 3])));
    for p in px.as_chunks_mut::<4>().0.iter_mut().filter(|p| p[3] > 0) {
        let c = [p[0], p[1], p[2]];
        if done.0 != c {
            done = (c, change(c, labs(c)));
        }
        p[..3].copy_from_slice(&done.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: &[u8], b: Rgb) -> bool {
        a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 3)
    }

    #[test]
    fn there_and_back() {
        for c in [[0, 0, 0], [255, 255, 255], [12, 200, 99], [255, 0, 0], [0, 0, 255], [128, 128, 128]] {
            assert!(near(&rgb(lab(c)), c), "{c:?}");
        }
    }

    #[test]
    fn the_folder_changes_and_its_emblem_does_not() {
        let (green, dark, white, red) = ([0x92, 0xb3, 0x72], [0x6f, 0x8c, 0x52], [255; 3], [0xe0, 0x20, 0x30]);
        let mut px: Vec<u8> = Vec::new();
        for (c, n) in [(green, 60), (dark, 10), (white, 10), (red, 10)] {
            px.extend([c[0], c[1], c[2], 255].repeat(n));
        }
        px.extend([1, 2, 3, 0]);
        let pink = [0xd6, 0x33, 0x6c];
        tint(&mut px, pink);
        let at = |i: usize| &px[i * 4..i * 4 + 3];
        assert!(near(&rgb(lab(pink)), pink));
        // The darker shade counts a little towards the main colour.
        assert!(at(0).iter().zip(pink).all(|(x, y)| x.abs_diff(y) < 14), "{:?}", at(0));
        let sum = |p: &[u8]| p.iter().map(|v| *v as u32).sum::<u32>();
        assert!(sum(at(65)) < sum(at(0)) && at(65)[0] > at(65)[1], "{:?}", at(65));
        assert_eq!((at(75), at(85)), (&white[..], &red[..]));
        assert_eq!(px[90 * 4..], [1, 2, 3, 0]);
    }

    #[test]
    fn a_grey_folder_takes_the_colour_too() {
        let mut px = [0x9a, 0x9a, 0x9a, 255].repeat(50);
        px.extend([255; 4].repeat(5));
        tint(&mut px, [0x25, 0x7d, 0xe0]);
        assert!(px[2] > px[0] + 60, "{:?}", &px[..4]);
        assert_eq!(px[200..204], [255; 4]);
    }

    #[test]
    fn nothing_to_see_is_no_problem() {
        tint(&mut [], [1, 2, 3]);
        let mut px = [9, 9, 9, 0].repeat(4);
        tint(&mut px, [1, 2, 3]);
        assert_eq!(px, [9, 9, 9, 0].repeat(4));
    }
}
