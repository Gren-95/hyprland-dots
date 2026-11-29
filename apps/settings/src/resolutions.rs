//! The resolutions the Displays panel offers for a monitor: the ones it
//! reports with its own aspect ratio, lower ones worked out from its own
//! resolution (`steps_down`; the GPU scales them up to fill the screen), and
//! the one in use. The list is cached per monitor (infocache.rs) under the
//! modes it reports.

use serde_json::{Value as Json, json};

use crate::infocache;

/// How far apart two aspect ratios may be and still count as one: 21:9
/// panels come as 3440 × 1440 and 2560 × 1080, which differ by 0.8%.
const SAME_ASPECT: f64 = 0.01;

/// The largest denominator of the fractions a resolution steps down by
/// (`steps_down`): eighths and coarser.
const MAX_STEP: i64 = 8;

/// Display timings take widths in whole blocks of this many pixels.
const WIDTH_BLOCK: i64 = 8;

/// One resolution a monitor can be set to.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolution {
    pub width: i64,
    pub height: i64,
    /// "1920 × 1200".
    pub label: String,
    /// Highest first, each (as hl.monitor takes it, "60.00"; its label,
    /// "60 Hz"). A resolution the monitor does not report has the rates of
    /// its own resolution.
    pub rates: Vec<(String, String)>,
}

/// "1920x1200@60.00" as (1920, 1200, "60.00"); the rate is "" without one.
pub fn split_mode(mode: &str) -> Option<(i64, i64, &str)> {
    let (size, rate) = mode.split_once('@').unwrap_or((mode, ""));
    let (w, h) = size.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?, rate))
}

fn size_label(width: i64, height: i64) -> String {
    format!("{width} × {height}")
}

/// "60.00" as "60 Hz", "143.97" as "143.97 Hz".
fn rate_label(rate: &str) -> String {
    match rate.parse::<f64>() {
        Ok(r) => format!("{} Hz", (r * 100.0).round() / 100.0),
        Err(_) => rate.to_string(),
    }
}

/// Lower resolutions with exactly the aspect ratio of `width` × `height`:
/// every fraction p/q of it from one half up, q at most MAX_STEP, that gives
/// whole pixels and a width in whole WIDTH_BLOCKs. Largest first; for
/// 1920 × 1200 these are 1680 × 1050 (7/8), 1600 × 1000 (5/6), 1536 × 960
/// (4/5), 1440 × 900 (3/4), 1280 × 800 (2/3), 1200 × 750 (5/8), 1152 × 720
/// (3/5) and 960 × 600 (1/2).
pub fn steps_down(width: i64, height: i64) -> Vec<(i64, i64)> {
    let mut sizes: Vec<(i64, i64)> = Vec::new();
    for q in 2..=MAX_STEP {
        for p in (q + 1) / 2..q {
            let whole = (width * p) % q == 0 && (height * p) % q == 0;
            let size = (width * p / q, height * p / q);
            if whole && size.0 % WIDTH_BLOCK == 0 && !sizes.contains(&size) {
                sizes.push(size);
            }
        }
    }
    sizes.sort_by_key(|s| std::cmp::Reverse(*s));
    sizes
}

fn same_aspect(a: (i64, i64), b: (i64, i64)) -> bool {
    let ratio = |(w, h): (i64, i64)| w as f64 / h as f64;
    (ratio(a) / ratio(b) - 1.0).abs() <= SAME_ASPECT
}

/// The resolutions to offer, largest first, and the monitor's own as a
/// label, from the modes the monitor reports
/// ("1920x1200@60.00Hz") and the mode in use ("1920x1200@60.00").
pub fn offered(available: &[&str], current: &str) -> (Vec<Resolution>, String) {
    let mut reported: Vec<Resolution> = Vec::new();
    for mode in available {
        let Some((width, height, rate)) = split_mode(mode.trim_end_matches("Hz")) else {
            continue;
        };
        let rate = (rate.to_string(), rate_label(rate));
        match reported.iter_mut().find(|r| (r.width, r.height) == (width, height)) {
            Some(r) if !r.rates.contains(&rate) => r.rates.push(rate),
            Some(_) => {}
            None => reported.push(Resolution {
                width,
                height,
                label: size_label(width, height),
                rates: vec![rate],
            }),
        }
    }
    let current = split_mode(current);
    let native = reported
        .iter()
        .max_by_key(|r| r.width * r.height)
        .map(|r| (r.width, r.height, r.rates.clone()))
        .or_else(|| current.map(|(w, h, rate)| (w, h, vec![(rate.to_string(), rate_label(rate))])));
    let Some((native_w, native_h, native_rates)) = native else {
        return (Vec::new(), String::new());
    };
    let mut list: Vec<Resolution> = reported
        .into_iter()
        .filter(|r| same_aspect((r.width, r.height), (native_w, native_h)))
        .collect();
    for (width, height) in steps_down(native_w, native_h) {
        if !list.iter().any(|r| (r.width, r.height) == (width, height)) {
            list.push(Resolution {
                width,
                height,
                label: size_label(width, height),
                rates: native_rates.clone(),
            });
        }
    }
    // The mode in use is always there, even with another aspect ratio.
    if let Some((width, height, rate)) = current {
        let rate = (rate.to_string(), rate_label(rate));
        match list.iter_mut().find(|r| (r.width, r.height) == (width, height)) {
            Some(r) if !r.rates.iter().any(|(_, l)| *l == rate.1) => r.rates.push(rate),
            Some(_) => {}
            None => list.push(Resolution {
                width,
                height,
                label: size_label(width, height),
                rates: vec![rate],
            }),
        }
    }
    let hz = |rate: &str| rate.parse::<f64>().unwrap_or(0.0);
    for r in &mut list {
        r.rates.sort_by(|a, b| hz(&b.0).total_cmp(&hz(&a.0)));
    }
    list.sort_by_key(|r| std::cmp::Reverse((r.width * r.height, r.width)));
    (list, size_label(native_w, native_h))
}

fn to_json(list: &[Resolution], native: &str) -> Json {
    let list: Vec<Json> = list
        .iter()
        .map(|r| json!({"width": r.width, "height": r.height, "label": r.label, "rates": r.rates}))
        .collect();
    json!({"list": list, "native": native})
}

fn from_json(v: &Json) -> Option<(Vec<Resolution>, String)> {
    let list = v["list"]
        .as_array()?
        .iter()
        .map(|r| {
            let rates = r["rates"]
                .as_array()?
                .iter()
                .map(|pair| Some((pair[0].as_str()?.to_string(), pair[1].as_str()?.to_string())))
                .collect::<Option<Vec<_>>>()?;
            Some(Resolution {
                width: r["width"].as_i64()?,
                height: r["height"].as_i64()?,
                label: r["label"].as_str()?.to_string(),
                rates,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some((list, v["native"].as_str()?.to_string()))
}

/// `offered`, cached for `output` under the modes it reports and the one in
/// use, so a monitor's list is worked out once.
pub fn offered_cached(output: &str, available: &[&str], current: &str) -> (Vec<Resolution>, String) {
    let name: String = output
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect();
    let key = format!("{}|{current}", available.join(","));
    let value = infocache::cached(&format!("display-{name}"), &key, || {
        let (list, native) = offered(available, current);
        to_json(&list, &native)
    });
    from_json(&value).unwrap_or_else(|| offered(available, current))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rates(r: &Resolution) -> Vec<&str> {
        r.rates.iter().map(|(v, _)| v.as_str()).collect()
    }

    fn sizes(list: &[Resolution]) -> Vec<(i64, i64)> {
        list.iter().map(|r| (r.width, r.height)).collect()
    }

    #[test]
    fn steps_down_keep_the_aspect_ratio_on_the_pixel_grid() {
        for (width, height) in [(1920, 1200), (2560, 1440), (3840, 2160), (3440, 1440), (2256, 1504)] {
            let steps = steps_down(width, height);
            assert!(!steps.is_empty(), "{width} × {height}");
            for (w, h) in &steps {
                assert_eq!(
                    w * height,
                    h * width,
                    "{w} × {h} keeps {width} × {height}'s aspect ratio"
                );
                assert_eq!(w % WIDTH_BLOCK, 0);
                assert!(*w < width && 2 * w >= width);
            }
            assert!(steps.windows(2).all(|p| p[0].0 > p[1].0), "largest first, no repeats");
        }
        // 7/8, 3/4 and 2/3 of 1920 × 1200.
        let laptop = steps_down(1920, 1200);
        for size in [(1680, 1050), (1440, 900), (1280, 800)] {
            assert!(laptop.contains(&size));
        }
        // 2/3 of 2560 is not a whole pixel.
        assert!(!steps_down(2560, 1440).contains(&(1707, 960)));
    }

    #[test]
    fn offers_the_steps_below_a_panel_that_reports_one_resolution() {
        let (list, native) = offered(&["1920x1200@60.00Hz", "1920x1200@48.00Hz"], "1920x1200@60.00");
        assert_eq!(native, "1920 × 1200");
        let mut expected = vec![(1920, 1200)];
        expected.extend(steps_down(1920, 1200));
        assert_eq!(sizes(&list), expected);
        // Worked-out ones take the rates of the monitor's own resolution.
        assert!(list.iter().all(|r| rates(r) == ["60.00", "48.00"]));
    }

    #[test]
    fn leaves_out_other_aspect_ratios_but_keeps_the_one_in_use() {
        // A 16:9 monitor reporting 4:3 and 5:4 modes, set to one of them.
        let available = [
            "2560x1440@143.97Hz",
            "2560x1440@59.95Hz",
            "1920x1080@60.00Hz",
            "1280x1024@75.02Hz",
            "1024x768@60.00Hz",
        ];
        let (list, _) = offered(&available, "1280x1024@75.02");
        let found = |size: (i64, i64)| list.iter().find(|r| (r.width, r.height) == size);
        assert!(found((1024, 768)).is_none());
        assert_eq!(rates(found((1280, 1024)).unwrap()), ["75.02"]);
        // A reported resolution keeps its own rates; a worked-out one has
        // the monitor's own.
        assert_eq!(rates(found((1920, 1080)).unwrap()), ["60.00"]);
        assert_eq!(rates(found((1600, 900)).unwrap()), ["143.97", "59.95"]);
        let areas: Vec<i64> = list.iter().map(|r| r.width * r.height).collect();
        assert!(areas.windows(2).all(|p| p[0] >= p[1]), "largest first");
    }

    #[test]
    fn caches_the_list_as_it_was_worked_out() {
        let (list, native) = offered(&["2560x1440@59.95Hz"], "2560x1440@59.95");
        assert_eq!(from_json(&to_json(&list, &native)), Some((list, native)));
    }

    #[test]
    fn labels_rates() {
        assert_eq!(rate_label("60.00"), "60 Hz");
        assert_eq!(rate_label("143.97"), "143.97 Hz");
    }
}
