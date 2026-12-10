//! Color themes: the Python app's palettes (settings "palette", the same keys and colors, so a
//! theme picked in one app shows in the other), each with a light and a dark set; Minimal is
//! made from its accent as the Python app makes it. Plus text size and roomy spacing.

/// One set of colors, in the order the window's Theme takes them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Set {
    pub window: u32,
    pub base: u32,
    pub text: u32,
    pub dim: u32,
    pub border: u32,
    pub accent: u32,
    pub select: u32,
    pub select_inactive: u32,
    pub hover: u32,
    pub seltext: u32,
}

const fn set(c: [u32; 10]) -> Set {
    Set { window: c[0], base: c[1], text: c[2], dim: c[3], border: c[4], accent: c[5], select: c[6], select_inactive: c[7], hover: c[8], seltext: c[9] }
}

/// A theme: its light set (None: dark only, as OLED), its dark set, and its font if not Windows'.
pub struct Theme {
    pub light: Option<Set>,
    pub dark: Set,
    pub font: Option<&'static str>,
}

// window, base, text, dim, border, accent, select, select_inactive, hover, seltext
const BURROW: (Set, Set) = (
    set([0xf3f4f6, 0xffffff, 0x1e2227, 0x6b7079, 0xe1e3e7, 0x2f6fed, 0xd6e4ff, 0xe6ebf3, 0xf2f5f9, 0x0f1a2e]),
    set([0x1b1c1f, 0x151618, 0xe3e4e6, 0x8a8d93, 0x2a2c31, 0x4d8dff, 0x24406f, 0x2a3242, 0x202226, 0xffffff]),
);
const PRIMARY: (Set, Set) = (
    set([0xeee7dd, 0xf8f5f1, 0x593e22, 0x836b49, 0xe4d7c3, 0xac9379, 0xe6dccb, 0xefe8de, 0xf2ece3, 0x432e14]),
    set([0x26211c, 0x2e261f, 0xd7c0a3, 0xab916d, 0x3b3026, 0x917959, 0x51402f, 0x3b3026, 0x342c23, 0xebdac6]),
);
const GREYSCALE: (Set, Set) = (
    set([0xf2f2f2, 0xffffff, 0x1f1f1f, 0x6e6e6e, 0xe0e0e0, 0x5c5c5c, 0xdcdcdc, 0xe8e8e8, 0xf4f4f4, 0x000000]),
    set([0x1c1c1c, 0x161616, 0xe2e2e2, 0x8c8c8c, 0x2c2c2c, 0xa8a8a8, 0x3a3a3a, 0x2e2e2e, 0x222222, 0xffffff]),
);
const SEPIA: (Set, Set) = (
    set([0xede0c8, 0xf6ecd9, 0x4a3720, 0x85704f, 0xdfcfae, 0xa0703c, 0xe3cfa6, 0xeadcc0, 0xf1e5cd, 0x2f2111]),
    set([0x2a2218, 0x30271c, 0xe3d3b5, 0xa99572, 0x3e3324, 0xc49a5e, 0x55442c, 0x403424, 0x372d20, 0xf5e8cf]),
);
const OLED: Set = set([0x000000, 0x000000, 0xd8d8d8, 0x7a7a7a, 0x1a1a1a, 0x5b8cff, 0x16264a, 0x141a26, 0x0c0c0c, 0xffffff]);
const CALM: (Set, Set) = (
    set([0xe9ece4, 0xf3f4ee, 0x3c4a40, 0x748278, 0xd9ded2, 0x6f9a7c, 0xd3e0d1, 0xe0e6dc, 0xedf0e8, 0x24322a]),
    set([0x1f2421, 0x232925, 0xc5cfc5, 0x879387, 0x2f3732, 0x7fa88a, 0x34473a, 0x2c352f, 0x28302b, 0xe4ece3]),
);
const STUDIO: (Set, Set) = (
    set([0xf5f4ef, 0xffffff, 0x1f1e1b, 0x73726c, 0xe6e4dc, 0x2c84db, 0xdcebfb, 0xecf2f9, 0xf3f2ec, 0x155fa8]),
    set([0x1f1e1d, 0x262624, 0xf2f1ec, 0x9c9a92, 0x3a3935, 0x5aa2ec, 0x1d3a5c, 0x2a3341, 0x2d2d2a, 0xa9d0f7]),
);
const FOREST: (Set, Set) = (
    set([0xe4efe1, 0xf3f9f1, 0x1c2a20, 0x5d7262, 0xcfe0cb, 0x367d4c, 0xc9e3c9, 0xd9e8d6, 0xe9f3e6, 0x163a22]),
    set([0x152019, 0x111a14, 0xdbe7dd, 0x89a08f, 0x233329, 0x4f9e68, 0x21452e, 0x1f3027, 0x1a271f, 0xf2fbf3]),
);

/// Minimal's accents: key, name, accent, how much it warms the surfaces.
pub const MINIMAL_ACCENTS: [(&str, &str, u32, f32); 8] = [
    ("white", "White", 0x8e8e93, 0.0),
    ("beige", "Beige", 0xc2a57a, 0.10),
    ("green", "Light green", 0x79b88a, 0.07),
    ("blue", "Light blue", 0x6aa7e0, 0.06),
    ("pink", "Light pink", 0xe391aa, 0.07),
    ("navy", "Navy blue", 0x1f3a68, 0.05),
    ("forest", "Forest green", 0x2f5d3a, 0.06),
    ("leather", "Brown leather", 0x7b4a2b, 0.12),
];

/// The palettes as the palette (Ctrl+Shift+P) lists them: settings value, name.
pub fn choices() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = [
        ("burrow", "Burrow (cool blue)"),
        ("forest", "Forest (light green / deep green)"),
        ("studio", "Studio (clean, warm neutral)"),
        ("primary", "Primary (warm, inspired by the Obsidian theme)"),
        ("greyscale", "Greyscale"),
        ("sepia", "Sepia"),
        ("oled", "OLED black (always dark)"),
        ("calm", "Calm (easy on the eyes)"),
    ]
    .into_iter()
    .map(|(k, n)| (k.to_string(), n.to_string()))
    .collect();
    v.extend(MINIMAL_ACCENTS.iter().map(|(k, n, _, _)| (format!("minimal-{k}"), format!("Minimal, {n} (clean, like macOS)"))));
    v
}

fn ch(c: u32, k: u32) -> f32 {
    ((c >> k) & 255) as f32
}

/// The color t of the way from a to b.
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let one = |k| ((ch(a, k) + (ch(b, k) - ch(a, k)) * t).round().clamp(0.0, 255.0) as u32) << k;
    one(16) | one(8) | one(0)
}

/// HSL lightness, 0..1 (QColor::lightnessF).
fn lightness(c: u32) -> f32 {
    let v = [ch(c, 16), ch(c, 8), ch(c, 0)];
    (v.iter().cloned().fold(0.0, f32::max) + v.iter().cloned().fold(255.0, f32::min)) / 2.0 / 255.0
}

/// Light and dark sets for one Minimal accent (the Python app's _minimal).
fn minimal(accent: u32, warm: f32) -> (Set, Set) {
    let deep = lightness(accent) < 0.45;
    let light = Set {
        window: mix(0xf5f5f7, accent, warm * 0.6),
        base: 0xffffff,
        text: 0x1d1d1f,
        dim: 0x86868b,
        border: mix(0xececef, accent, warm * 0.5),
        accent,
        select: mix(0xffffff, accent, if deep { 0.20 } else { 0.32 }),
        select_inactive: mix(0xffffff, 0x8e8e93, 0.14),
        hover: mix(0xffffff, accent, 0.06),
        seltext: if deep { accent } else { mix(0x1d1d1f, accent, 0.25) },
    };
    let lit = mix(accent, 0xffffff, if deep { 0.45 } else { 0.1 });
    let dark = Set {
        window: mix(0x232325, accent, warm * 0.4),
        base: 0x1c1c1e,
        text: 0xf5f5f7,
        dim: 0x98989d,
        border: mix(0x2f2f32, accent, warm * 0.3),
        accent: lit,
        select: mix(0x1c1c1e, if deep { accent } else { lit }, if deep { 0.55 } else { 0.38 }),
        select_inactive: mix(0x1c1c1e, 0xffffff, 0.09),
        hover: mix(0x1c1c1e, 0xffffff, 0.05),
        seltext: 0xffffff,
    };
    (light, dark)
}

/// The theme for a "palette" setting (unknown ones: Burrow's).
pub fn theme(key: &str) -> Theme {
    let both = |(l, d): (Set, Set)| Theme { light: Some(l), dark: d, font: None };
    match key {
        "forest" => both(FOREST),
        "studio" => both(STUDIO),
        "primary" => Theme { font: Some("Inter"), ..both(PRIMARY) },
        "greyscale" => both(GREYSCALE),
        "sepia" => both(SEPIA),
        "oled" => Theme { light: None, dark: OLED, font: None },
        "calm" => both(CALM),
        "minimal" => both(minimal(MINIMAL_ACCENTS[0].2, MINIMAL_ACCENTS[0].3)),
        k => match k.strip_prefix("minimal-").and_then(|a| MINIMAL_ACCENTS.iter().find(|m| m.0 == a)) {
            Some(m) => both(minimal(m.2, m.3)),
            None => both(BURROW),
        },
    }
}

/// The text sizes the Python app offers (percent), with their names.
pub const TEXT_SIZES: [(i64, &str); 5] = [(90, "Smaller"), (100, "Standard"), (112, "Large"), (125, "Larger"), (150, "Largest")];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burrow_is_the_window_default() {
        let t = theme("nonsense");
        assert_eq!(t.light.unwrap().accent, 0x2f6fed);
        assert_eq!(t.dark.accent, 0x4d8dff);
        assert!(theme("oled").light.is_none());
        assert_eq!(theme("primary").font, Some("Inter"));
    }

    #[test]
    fn minimal_like_python() {
        // theme._minimal("#8e8e93", 0.0) and ("#1f3a68", 0.05), worked out by hand
        let (l, d) = minimal(0x8e8e93, 0.0);
        assert_eq!(l.window, 0xf5f5f7);
        assert_eq!(l.select, mix(0xffffff, 0x8e8e93, 0.32));
        assert_eq!(d.accent, mix(0x8e8e93, 0xffffff, 0.1));
        let (l, _) = minimal(0x1f3a68, 0.05);
        assert_eq!(l.seltext, 0x1f3a68); // a deep accent is the selected text's color
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
        assert_eq!(choices().len(), 16);
    }
}
