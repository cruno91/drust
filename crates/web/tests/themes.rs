//! Every theme can be read by everyone: its colours meet the contrast that
//! WCAG 2.2 level AA asks for, in light mode and in dark mode.

#![allow(clippy::unwrap_used)]

use std::{collections::BTreeMap, path::PathBuf};

/// Text, and what it is drawn on. Small text needs 4.5:1 (WCAG 1.4.3).
const TEXT: &[(&str, &str)] = &[
    ("foreground", "background"),
    ("card-foreground", "card"),
    ("popover-foreground", "popover"),
    ("primary-foreground", "primary"),
    ("secondary-foreground", "secondary"),
    ("muted-foreground", "background"),
    ("muted-foreground", "muted"),
    ("muted-foreground", "card"),
    ("accent-foreground", "accent"),
    ("destructive-foreground", "destructive"),
    ("success-foreground", "success"),
    ("warning-foreground", "warning"),
    // Links, and messages written in these colours.
    ("primary", "background"),
    ("primary", "card"),
    ("primary", "muted"),
    ("destructive", "background"),
    ("destructive", "card"),
    ("success", "background"),
    ("success", "card"),
    ("warning", "background"),
    ("warning", "card"),
    ("sidebar-foreground", "sidebar"),
    ("sidebar-accent-foreground", "sidebar-accent"),
    ("sidebar-primary-foreground", "sidebar-primary"),
    ("sidebar-primary", "sidebar"),
    ("muted-foreground", "sidebar"),
];

/// Parts of controls that people need to see, against what is next to them.
/// They need 3:1 (WCAG 1.4.11).
const CONTROLS: &[(&str, &str)] = &[
    ("input", "background"),
    ("input", "card"),
    ("input", "popover"),
    ("input", "sidebar"),
    ("ring", "background"),
    ("ring", "card"),
    ("ring", "muted"),
    ("ring", "popover"),
    ("sidebar-ring", "sidebar"),
    ("sidebar-ring", "sidebar-accent"),
];

#[derive(Debug, Clone, Copy)]
struct Rgb(f64, f64, f64);

impl Rgb {
    fn parse(hex: &str) -> Option<Self> {
        let digits = hex.trim().strip_prefix('#')?;
        let long: String = match digits.len() {
            3 => digits.chars().flat_map(|c| [c, c]).collect(),
            6 => digits.to_owned(),
            _ => return None,
        };
        let channel = |at: usize| {
            u8::from_str_radix(long.get(at..at + 2)?, 16)
                .ok()
                .map(|value| f64::from(value) / 255.0)
        };
        Some(Self(channel(0)?, channel(2)?, channel(4)?))
    }

    /// Relative luminance, as WCAG defines it.
    fn luminance(self) -> f64 {
        let linear = |c: f64| {
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.0) + 0.7152 * linear(self.1) + 0.0722 * linear(self.2)
    }
}

fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (a.luminance(), b.luminance());
    let (light, dark) = if a > b { (a, b) } else { (b, a) };
    (light + 0.05) / (dark + 0.05)
}

/// The colours a theme sets, by name without `--`, as (light, dark).
fn colours(css: &str) -> BTreeMap<String, (Rgb, Rgb)> {
    let without_comments: String = css
        .split("*/")
        .map(|part| part.split("/*").next().unwrap_or(""))
        .collect();
    let mut found = BTreeMap::new();
    for declaration in without_comments.split(';') {
        // The first declaration of a rule comes after its selector.
        let declaration = declaration.rsplit('{').next().unwrap_or_default();
        let Some((name, value)) = declaration.trim().split_once(':') else {
            continue;
        };
        let Some(name) = name.trim().strip_prefix("--") else {
            continue;
        };
        let Some(pair) = value
            .trim()
            .strip_prefix("light-dark(")
            .and_then(|rest| rest.strip_suffix(')'))
        else {
            continue;
        };
        let (light, dark) = pair.split_once(',').unwrap_or_else(|| {
            panic!("--{name} needs a light and a dark colour: {pair}");
        });
        let parse = |text: &str| {
            Rgb::parse(text).unwrap_or_else(|| {
                panic!("--{name}: {text} is not a hex colour, which the contrast test needs")
            })
        };
        found.insert(name.to_owned(), (parse(light), parse(dark)));
    }
    found
}

fn themes_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../frontend/src/themes")
}

fn read(theme: &str) -> String {
    std::fs::read_to_string(themes_dir().join(theme).join("theme.css")).unwrap()
}

/// What is wrong with a theme, which sets `own` over the default theme.
fn failures(
    default: &BTreeMap<String, (Rgb, Rgb)>,
    own: &BTreeMap<String, (Rgb, Rgb)>,
) -> Vec<String> {
    let mut all = default.clone();
    all.extend(own.iter().map(|(name, pair)| (name.clone(), *pair)));
    let mut wrong = Vec::new();
    for (pairs, needed) in [(TEXT, 4.5), (CONTROLS, 3.0)] {
        for (front, back) in pairs {
            let (Some(front_pair), Some(back_pair)) = (all.get(*front), all.get(*back)) else {
                wrong.push(format!("--{front} or --{back} is missing"));
                continue;
            };
            for (mode, front_colour, back_colour) in [
                ("light", front_pair.0, back_pair.0),
                ("dark", front_pair.1, back_pair.1),
            ] {
                let ratio = contrast(front_colour, back_colour);
                if ratio < needed {
                    wrong.push(format!(
                        "{mode}: --{front} on --{back} is {ratio:.2}:1, needs {needed}:1"
                    ));
                }
            }
        }
    }
    wrong
}

#[test]
fn every_theme_has_enough_contrast_in_light_and_dark() {
    let default = colours(&read("default"));
    assert!(default.len() >= 30, "{:?}", default.keys());
    let mut checked = 0;
    for folder in std::fs::read_dir(themes_dir()).unwrap() {
        let folder = folder.unwrap();
        if !folder.file_type().unwrap().is_dir() {
            continue;
        }
        let id = folder.file_name().into_string().unwrap();
        let wrong = failures(&default, &colours(&read(&id)));
        assert!(wrong.is_empty(), "the theme {id}:\n{}", wrong.join("\n"));
        checked += 1;
    }
    assert!(checked >= 2);
}

#[test]
fn contrast_is_measured_as_wcag_does() {
    let white = Rgb::parse("#fff").unwrap();
    let black = Rgb::parse("#000000").unwrap();
    assert!((contrast(white, black) - 21.0).abs() < 1e-9);
    assert!((contrast(white, white) - 1.0).abs() < 1e-9);
    // A known pair: #767676 on white is just over 4.5:1.
    let grey = Rgb::parse("#767676").unwrap();
    let ratio = contrast(grey, white);
    assert!(ratio > 4.5 && ratio < 4.6, "{ratio}");
    assert!(Rgb::parse("767676").is_none());
    assert!(Rgb::parse("#12345").is_none());
    assert!(Rgb::parse("#gggggg").is_none());
}

#[test]
fn a_theme_with_too_little_contrast_is_caught() {
    let default = colours(&read("default"));
    let pale = colours(":root[data-theme='pale'] { --input: light-dark(#eeeeee, #222222); }");
    let wrong = failures(&default, &pale);
    assert!(
        wrong
            .iter()
            .any(|line| line.starts_with("light: --input on --background")),
        "{wrong:?}"
    );
    assert!(
        wrong
            .iter()
            .any(|line| line.starts_with("dark: --input on --background")),
        "{wrong:?}"
    );
}
