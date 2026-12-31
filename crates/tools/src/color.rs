//! Couleurs : #rrvvbb, rgb(…) et hsl(…).

use crate::{Act, Context, Line};

pub fn convert(text: &str, _: &Context) -> Vec<Line> {
    let Some([r, g, b]) = parse(text) else {
        return Vec::new();
    };
    let (h, s, l) = to_hsl(r, g, b);
    let swatch = Some(u32::from_be_bytes([0, r, g, b]));
    [
        (format!("#{r:02x}{g:02x}{b:02x}"), "HEX"),
        (format!("rgb({r}, {g}, {b})"), "RGB"),
        (format!("hsl({h}, {s}%, {l}%)"), "HSL"),
    ]
    .map(|(title, kind)| Line {
        act: Act::Copy(title.clone()),
        title,
        subtitle: kind.into(),
        swatch,
        emoji: None,
    })
    .into()
}

fn parse(text: &str) -> Option<[u8; 3]> {
    let text = text.trim().to_ascii_lowercase();
    if let Some((kind, rest)) = text.split_once('(') {
        let rest = rest.strip_suffix(')')?;
        let parts: Vec<f64> = rest
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .take(3)
            .map(|p| p.trim_end_matches(['%', '°']).parse().ok())
            .collect::<Option<_>>()?;
        let [a, b, c] = parts[..] else { return None };
        return match kind.trim() {
            "rgb" | "rgba" => {
                let part = |x: f64| (0.0..=255.0).contains(&x).then_some(x.round() as u8);
                Some([part(a)?, part(b)?, part(c)?])
            }
            "hsl" | "hsla" => {
                let percent = |x: f64| (0.0..=100.0).contains(&x).then_some(x / 100.0);
                a.is_finite()
                    .then_some(from_hsl(a.rem_euclid(360.0), percent(b)?, percent(c)?))
            }
            _ => None,
        };
    }
    let hex = text.strip_prefix('#').unwrap_or(&text);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok();
    let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    match hex.len() {
        3 => Some([digit(0)? * 17, digit(1)? * 17, digit(2)? * 17]),
        // Les deux derniers chiffres de huit donnent la transparence.
        6 | 8 => Some([pair(0)?, pair(2)?, pair(4)?]),
        _ => None,
    }
}

fn to_hsl(r: u8, g: u8, b: u8) -> (u32, u32, u32) {
    let [r, g, b] = [r, g, b].map(|x| f64::from(x) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d == 0.0 {
        return (0, 0, (l * 100.0).round() as u32);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    let round = |x: f64| x.round() as u32;
    (round(h * 60.0) % 360, round(s * 100.0), round(l * 100.0))
}

fn from_hsl(h: f64, s: f64, l: f64) -> [u8; 3] {
    let a = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n| {
        let k = (n + h / 30.0) % 12.0;
        let x = l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (x * 255.0).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use crate::tests::ask;

    #[test]
    fn converts_both_ways() {
        let orange = ["#ff8800", "rgb(255, 136, 0)", "hsl(32, 100%, 50%)"];
        assert_eq!(ask("#ff8800"), orange);
        assert_eq!(ask("#F80"), orange);
        assert_eq!(ask("rgb(255 136 0)"), orange);
        assert_eq!(ask("couleur hsl(32, 100%, 50%)")[0], "#ff8800");
        assert_eq!(ask("couleur ffffff")[2], "hsl(0, 0%, 100%)");
        for bad in [
            "#ff88",
            "rgb(256, 0, 0)",
            "sin(1, 2, 3)",
            "couleur zut",
            "#ééé",
        ] {
            assert!(ask(bad).is_empty(), "{bad}");
        }
    }
}
