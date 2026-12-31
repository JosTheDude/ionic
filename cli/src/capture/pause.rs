//! Pauses are kept as time ranges, so logs read later still respect them.

use super::now_ms;
use crate::store::Store;
use anyhow::{Result, bail};
use chrono::{Local, TimeZone};

pub struct Pauses(Vec<(i64, i64)>);

impl Pauses {
    pub fn load(store: &Store) -> Result<Self> {
        Ok(Self(
            store
                .get("pauses")?
                .map(|s| serde_json::from_str(&s))
                .transpose()?
                .unwrap_or_default(),
        ))
    }

    pub fn covers(&self, ts: i64) -> bool {
        self.0
            .iter()
            .any(|(start, end)| (*start..*end).contains(&ts))
    }

    /// When the current pause ends.
    pub fn until(&self, now: i64) -> Option<i64> {
        self.0
            .iter()
            .filter(|(start, end)| (*start..*end).contains(&now))
            .map(|p| p.1)
            .max()
    }

    fn set_end(&mut self, now: i64, end: i64) {
        match self.0.last_mut().filter(|p| p.1 > now) {
            Some(p) => p.1 = end,
            None => self.0.push((now, end)),
        }
    }

    fn save(&self, store: &Store) -> Result<()> {
        store.set("pauses", &serde_json::to_string(&self.0)?)
    }
}

pub fn clock(ms: i64) -> String {
    Local.timestamp_millis_opt(ms).single().map_or_else(
        || "unknown".into(),
        |t| t.format("%a %-d %b %H:%M").to_string(),
    )
}

pub fn pause(time: &str, json: bool) -> Result<()> {
    let Some(ms) = duration(time) else {
        bail!("\"{time}\" isn't a length of time. Try `ionic pause 30m` or `ionic pause 1h`.");
    };
    let store = Store::open_default()?;
    let mut pauses = Pauses::load(&store)?;
    let now = now_ms();
    pauses.set_end(now, now + ms);
    pauses.save(&store)?;
    if json {
        println!("{}", serde_json::json!({ "paused_until": now + ms }));
    } else {
        println!(
            "Paused until {}. Nothing is recorded until then. Resume early with `ionic resume`.",
            clock(now + ms)
        );
    }
    Ok(())
}

pub fn resume(json: bool) -> Result<()> {
    let store = Store::open_default()?;
    let mut pauses = Pauses::load(&store)?;
    let now = now_ms();
    let was_paused = pauses.until(now).is_some();
    if was_paused {
        pauses.set_end(now, now);
        pauses.save(&store)?;
    }
    if json {
        println!("{}", serde_json::json!({ "was_paused": was_paused }));
    } else {
        println!(
            "{}",
            if was_paused {
                "Tracking again."
            } else {
                "Ionic wasn't paused."
            }
        );
    }
    Ok(())
}

/// `30m`, `1h`, `1h30m`, `2d`; at most 30 days.
fn duration(s: &str) -> Option<i64> {
    let (mut total, mut digits) = (0i64, String::new());
    for c in s.trim().chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let unit = match c.to_ascii_lowercase() {
            'm' => 60_000,
            'h' => 3_600_000,
            'd' => 86_400_000,
            _ => return None,
        };
        total = total.checked_add(digits.parse::<i64>().ok()?.checked_mul(unit)?)?;
        digits.clear();
    }
    (digits.is_empty() && total > 0 && total <= 30 * 86_400_000).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_ranges() {
        assert_eq!(duration("1h30m"), Some(5_400_000));
        for bad in [
            "",
            "10",
            "h",
            "0m",
            "-5m",
            "99d",
            "1w",
            "99999999999999999999h",
        ] {
            assert_eq!(duration(bad), None, "{bad}");
        }
        let mut p = Pauses(vec![]);
        p.set_end(100, 200);
        p.set_end(150, 500);
        assert_eq!(p.until(160), Some(500));
        p.set_end(300, 300);
        assert!(p.covers(250) && !p.covers(300));
        p.set_end(400, 450);
        assert_eq!(p.0, [(100, 300), (400, 450)]);
    }
}
