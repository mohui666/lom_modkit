//! Inclusive, equally likely rolls (0..=max) before the player's reroll.
//! Each matching row contributes a fixed or scaled signed amount once.
use serde_json::Value;

pub const MAX_ROWS: usize = 8;

pub fn applies(row: &Value, observed: i64) -> bool {
    if row["source"] == "fixed" {
        return true;
    }
    let target = row["threshold"].as_i64().unwrap_or_default();
    match row["op"].as_str() {
        Some(">=") => observed >= target,
        Some(">") => observed > target,
        Some("<=") => observed <= target,
        Some("<") => observed < target,
        Some("==") => observed == target,
        Some("~=") => observed != target,
        _ => false,
    }
}

/// Keep the product integral until division in both Rust and MoonSharp.
pub fn hundredths(row: &Value) -> Option<i64> {
    let factor = row.get("multiplier")?.as_f64()?;
    let units = (factor * 100.).round();
    (units.abs() <= 999900. && units / 100. == factor).then_some(units as i64)
}

pub fn contribution(row: &Value, observed: i64) -> i64 {
    if !applies(row, observed) {
        return 0;
    }
    let amount = match hundredths(row) {
        Some(units) => observed.saturating_mul(units) / 100,
        None => row["value"].as_i64().unwrap_or_default(),
    };
    amount.clamp(-9999, 9999)
}

pub fn range(node: &Value) -> (i64, i64) {
    if let Some(rows) = node["modifiers"].as_array().filter(|rows| !rows.is_empty()) {
        rows.iter().fold((0, 0), |(low, high), row| {
            let value = row["value"].as_i64().unwrap_or(0).clamp(-9999, 9999);
            if hundredths(row).is_some() {
                // A scaled amount is monotone on either side of the threshold.
                let (min, max) = match row["source"].as_str() {
                    Some("affinity") => (0, 100),
                    Some("talent") => (0, i32::MAX as i64),
                    _ => (i32::MIN as i64, i32::MAX as i64),
                };
                let t = row["threshold"]
                    .as_i64()
                    .unwrap_or_default()
                    .clamp(min, max);
                let values =
                    [min, max, (t - 1).max(min), t, (t + 1).min(max)].map(|x| contribution(row, x));
                (
                    low + values.iter().min().unwrap(),
                    high + values.iter().max().unwrap(),
                )
            } else if row["source"] == "fixed" {
                (low + value, high + value)
            } else {
                (low + value.min(0), high + value.max(0))
            }
        })
    } else {
        let n = node["bonus"].as_i64().unwrap_or(0).clamp(-9999, 9999);
        (n, n)
    }
}

/// Number of outcomes through the inclusive upper bound. Taking the difference
/// of adjacent cumulative counts also handles temporarily unreachable bands.
pub fn through(max: i64, bonus: i64, upper: i64) -> i64 {
    upper
        .saturating_sub(bonus)
        .saturating_add(1)
        .clamp(0, max + 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proposal {
    pub boundary: usize,
    pub upper: i64,
    pub hits: i64,
}

/// Alter exactly one edge. The last band has no upper bound, so it moves the
/// preceding cut instead. Other cuts and strict ordering are preserved.
pub fn suggest(
    rows: &[Value],
    band: usize,
    max: i64,
    bonus: i64,
    possible: (i64, i64),
    target: f64,
) -> Option<Proposal> {
    if !(2..=4).contains(&rows.len())
        || band >= rows.len()
        || !(1..=9999).contains(&max)
        || !target.is_finite()
    {
        return None;
    }
    let last = band + 1 == rows.len();
    let boundary = if last { band - 1 } else { band };
    let lower = if boundary == 0 {
        possible.0
    } else {
        rows[boundary - 1]["upper"]
            .as_i64()?
            .checked_add(1)?
            .max(possible.0)
    };
    let mut higher = possible.1.checked_add(max - 1)?;
    if boundary + 2 < rows.len() {
        higher = higher.min(rows[boundary + 1]["upper"].as_i64()?.checked_sub(1)?);
    }
    if higher < lower {
        return None;
    }
    let count = ((max + 1) as f64 * target.clamp(0., 1.)).round() as i64;
    let before = through(max, bonus, lower.saturating_sub(1));
    let cumulative = if last {
        max + 1 - count
    } else {
        before + count
    };
    let upper = bonus.saturating_add(cumulative - 1).clamp(lower, higher);
    let actual = through(max, bonus, upper);
    let hits = if last {
        max + 1 - actual
    } else {
        actual - before
    };
    Some(Proposal {
        boundary,
        upper,
        hits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn all_bands_match_enumeration_even_at_extremes() {
        for bonus in [-150, -3, 0, 4, 5, 10, 20, 40, 191] {
            for max in [1, 99, 100, 9999] {
                let mut prev = 0;
                let mut low = i64::MIN;
                for upper in [-1, 49, 81, i64::MAX] {
                    let n = through(max, bonus, upper);
                    assert_eq!(
                        n - prev,
                        (0..=max)
                            .filter(|r| low <= r + bonus && r + bonus <= upper)
                            .count() as i64
                    );
                    low = upper.saturating_add(1);
                    prev = n;
                }
                assert_eq!(prev, max + 1);
            }
        }
        let rows = [json!({"upper":49}), json!({})];
        let proposal = suggest(&rows, 1, 100, 0, (0, 0), 0.70).unwrap();
        assert_eq!((proposal.upper, proposal.hits), (29, 71));
        assert_eq!(through(100, 4, 49), 46);
        assert_eq!(through(100, 5, 49), 45);
    }

    #[test]
    fn every_band_gets_the_nearest_valid_probability_for_the_current_state() {
        let rows = [
            json!({"upper":12}),
            json!({"upper":49}),
            json!({"upper":83}),
            json!({}),
        ];
        for bonus in [-20, 0, 5, 31] {
            for band in 0..4 {
                for percent in [0., 0.07, 0.40, 0.70, 0.82, 1.] {
                    let trial = suggest(&rows, band, 100, bonus, (-20, 31), percent).unwrap();
                    let mut best = f64::INFINITY;
                    for upper in -20..131 {
                        let mut cuts = [12, 49, 83];
                        cuts[trial.boundary] = upper;
                        if cuts[0] >= cuts[1] || cuts[1] >= cuts[2] {
                            continue;
                        }
                        let actual = (0..=100)
                            .filter(|r| cuts.partition_point(|cut| *cut < r + bonus) == band)
                            .count();
                        best = best.min((actual as f64 / 101. - percent).abs());
                        if upper == trial.upper {
                            assert_eq!(actual as i64, trial.hits);
                        }
                    }
                    assert!((trial.hits as f64 / 101. - percent).abs() <= best + 1e-12);
                }
            }
        }
        assert!(suggest(&rows, 4, 100, 0, (0, 0), 0.4).is_none());
        assert!(suggest(&rows, 1, 1, 0, (0, 0), 0.4).is_none());
    }

    #[test]
    fn scaled_dice_match_thresholds_and_truncate_toward_zero() {
        let mut row = json!({"source":"affinity","key":"sister1","op":">=","threshold":50,
            "multiplier":-0.5,"name":"交情"});
        assert_eq!(contribution(&row, 49), 0);
        assert_eq!(contribution(&row, 50), -25);
        assert_eq!(contribution(&row, 55), -27);
        assert_eq!(range(&json!({"modifiers":[row]})), (-50, 0));
        row["multiplier"] = json!(0.29);
        assert_eq!(contribution(&row, 100), 29);
        row["op"] = json!("==");
        assert_eq!(range(&json!({"modifiers":[row]})), (0, 14));
        row["multiplier"] = json!(9999);
        assert_eq!(contribution(&row, 50), 9999);
        row["source"] = json!("stat");
        row["op"] = json!("<");
        assert_eq!(contribution(&row, -50), -9999);
    }

    #[test]
    fn dice_reject_ambiguous_or_invalid_scaling() {
        let validate = |row: &Value| {
            crate::validate::dice_modifiers(
                &json!({"modifiers":[row]}),
                crate::validate::editor_data(),
            )
        };
        let mut row = json!({"source":"affinity","key":"sister1","op":">=","threshold":1,
            "multiplier":1.5,"name":"交情"});
        assert!(validate(&row).is_ok());
        row["value"] = json!(3);
        assert!(validate(&row).is_err());
        row.as_object_mut().unwrap().remove("value");
        for bad in [json!(1.001), json!(-10000), json!("2"), Value::Null] {
            row["multiplier"] = bad;
            assert!(validate(&row).is_err());
        }
        assert!(validate(&json!({"source":"fixed","name":"固定","multiplier":1})).is_err());
    }

    #[test]
    fn details_supersede_legacy_bonus_without_losing_cancellation() {
        let node = json!({"bonus":12,"modifiers":[
            {"source":"fixed","value":-4},
            {"source":"affinity","op":">=","threshold":60,"value":4}]});
        assert_eq!(range(&node), (-4, 0));
        assert!(!applies(&node["modifiers"][1], 59));
        assert!(applies(&node["modifiers"][1], 60));
    }
}
