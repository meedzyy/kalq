//! Perceptual checks for the default colour system (H3 "Instrument"): the categorical default must
//! stay distinguishable under colour-vision-deficiency simulation, sequential ramps must rise
//! monotonically in lightness, and diverging ramps must be symmetric around a neutral midpoint.

use kalq_viz::echarts::{
    categorical_palette, CATEGORICAL_DEFAULT, DIVERGING_DARK, DIVERGING_LIGHT, SEQUENTIAL_VIRIDIS,
    SEQUENTIAL_VIRIDIS_DARK,
};
use kalq_viz::{to_echarts_option, ChartSpec, DataTable, Mark};
use serde_json::{json, Value};

/// Machado et al. (2009) CVD simulation matrices, severity 1.0, applied in linear sRGB.
const DEUTAN: [[f64; 3]; 3] = [
    [0.367322, 0.860646, -0.227968],
    [0.280085, 0.672501, 0.047413],
    [-0.011820, 0.042940, 0.968881],
];
const PROTAN: [[f64; 3]; 3] = [
    [0.152286, 1.052583, -0.204868],
    [0.114503, 0.786281, 0.099216],
    [-0.003882, -0.048116, 1.051998],
];
const TRITAN: [[f64; 3]; 3] = [
    [1.255528, -0.076749, -0.178779],
    [-0.078411, 0.930809, 0.147602],
    [0.004733, 0.691367, 0.303900],
];

fn linear_rgb(hex: &str) -> [f64; 3] {
    let h = hex.trim_start_matches('#');
    let ch = |i: usize| {
        let c = u8::from_str_radix(&h[i..i + 2], 16).unwrap() as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    [ch(0), ch(2), ch(4)]
}

fn simulate(rgb: [f64; 3], m: &[[f64; 3]; 3]) -> [f64; 3] {
    let mut out = [0.0; 3];
    for (i, row) in m.iter().enumerate() {
        out[i] = (row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]).clamp(0.0, 1.0);
    }
    out
}

fn oklab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn lightness(hex: &str) -> f64 {
    oklab(linear_rgb(hex))[0]
}

/// Smallest pairwise OKLab distance over normal vision and the three CVD simulations.
fn min_cvd_distance(palette: &[&str]) -> (f64, String) {
    let mut worst = (f64::MAX, String::new());
    let views: [(&str, Option<&[[f64; 3]; 3]>); 4] = [
        ("normal", None),
        ("deuteranopia", Some(&DEUTAN)),
        ("protanopia", Some(&PROTAN)),
        ("tritanopia", Some(&TRITAN)),
    ];
    for (name, m) in views {
        let labs: Vec<[f64; 3]> = palette
            .iter()
            .map(|h| {
                let rgb = linear_rgb(h);
                oklab(m.map_or(rgb, |m| simulate(rgb, m)))
            })
            .collect();
        for i in 0..labs.len() {
            for j in i + 1..labs.len() {
                let d = dist(labs[i], labs[j]);
                if d < worst.0 {
                    worst = (d, format!("{} vs {} under {name}", palette[i], palette[j]));
                }
            }
        }
    }
    worst
}

#[test]
fn categorical_default_is_colourblind_safe() {
    let (d, pair) = min_cvd_distance(&CATEGORICAL_DEFAULT);
    assert!(
        d >= 0.06,
        "categorical default too close: {pair} (OKLab {d:.3})"
    );
    // the first six (the common case) get a stricter bar
    let (d6, pair6) = min_cvd_distance(&CATEGORICAL_DEFAULT[..6]);
    assert!(d6 >= 0.075, "first six too close: {pair6} (OKLab {d6:.3})");
}

#[test]
fn old_editorial_palette_fails_the_same_bar() {
    // documents why the default changed: the muted editorial set collapses under deuteranopia
    let (d, _) = min_cvd_distance(categorical_palette(Some("editorial")));
    assert!(d < 0.06);
}

#[test]
fn default_name_resolves_to_cvd_safe_palette() {
    for name in [None, Some("default"), Some("kalq"), Some("Instrument")] {
        assert_eq!(categorical_palette(name), &CATEGORICAL_DEFAULT[..]);
    }
    assert_ne!(
        categorical_palette(Some("vibrant"))[0],
        CATEGORICAL_DEFAULT[0]
    );
}

#[test]
fn sequential_ramps_rise_monotonically_in_lightness() {
    for ramp in [&SEQUENTIAL_VIRIDIS, &SEQUENTIAL_VIRIDIS_DARK] {
        let ls: Vec<f64> = ramp.iter().map(|h| lightness(h)).collect();
        for w in ls.windows(2) {
            assert!(w[1] > w[0] + 0.05, "ramp {ramp:?} not monotonic: {ls:?}");
        }
    }
    // dark-mode low end is lifted away from a dark surface (~L 0.20)
    assert!(lightness(SEQUENTIAL_VIRIDIS_DARK[0]) > 0.40);
}

#[test]
fn diverging_ramps_are_symmetric_around_a_neutral_midpoint() {
    for (ramp, light_mid) in [(&DIVERGING_LIGHT, true), (&DIVERGING_DARK, false)] {
        let ls: Vec<f64> = ramp.iter().map(|h| lightness(h)).collect();
        assert!((ls[0] - ls[4]).abs() < 0.06, "ends unbalanced: {ls:?}");
        assert!(
            (ls[1] - ls[3]).abs() < 0.06,
            "inner stops unbalanced: {ls:?}"
        );
        if light_mid {
            assert!(
                ls[2] > ls[1] && ls[1] > ls[0],
                "light midpoint must be brightest: {ls:?}"
            );
        } else {
            assert!(
                ls[2] < ls[1] && ls[1] < ls[0],
                "dark midpoint must be darkest: {ls:?}"
            );
        }
        let mid = oklab(linear_rgb(ramp[2]));
        assert!(mid[1].hypot(mid[2]) < 0.02, "midpoint must be neutral");
        // the two ends must not be confused under red-green CVD
        let (d, pair) = min_cvd_distance(&[ramp[0], ramp[4]]);
        assert!(d >= 0.1, "diverging ends collapse: {pair}");
    }
}

fn find_colors(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(o) => {
            if let Some(Value::Array(c)) = o.get("inRange").and_then(|r| r.get("color")) {
                out.extend(c.iter().filter_map(|x| x.as_str().map(str::to_string)));
            }
            o.values().for_each(|x| find_colors(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| find_colors(x, out)),
        _ => {}
    }
}

#[test]
fn compiled_options_use_the_perceptual_defaults() {
    let data = DataTable {
        columns: vec!["x".into(), "y".into(), "c".into()],
        rows: vec![json!([1, 2, 3]), json!([2, 3, 9]), json!([3, 1, 5])]
            .into_iter()
            .map(|r| r.as_array().unwrap().clone())
            .collect(),
    };
    let mut spec: ChartSpec = serde_json::from_value(json!({
        "mark": "scatter",
        "encodings": {"x": {"field": "x"}, "y": {"field": "y"}, "color": {"field": "c"}}
    }))
    .unwrap();
    let opt = to_echarts_option(&spec, &data);
    let base = opt.get("baseOption").unwrap_or(&opt);
    assert_eq!(base["color"], json!(CATEGORICAL_DEFAULT));
    let mut ramps = Vec::new();
    find_colors(&opt, &mut ramps);
    assert!(!ramps.is_empty(), "numeric colour must produce a visualMap");
    assert!(
        ramps
            .iter()
            .all(|c| SEQUENTIAL_VIRIDIS.contains(&c.as_str())),
        "{ramps:?}"
    );
    for rainbow in ["#3B82F6", "#10B981", "#F59E0B", "#E11D48"] {
        assert!(
            !opt.to_string().contains(rainbow),
            "rainbow colour {rainbow} leaked"
        );
    }
    spec.mark = Mark::Bar;
    let _ = to_echarts_option(&spec, &data); // compiles without panicking
}
