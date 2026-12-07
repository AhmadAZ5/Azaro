// /limiter: how much of the weekly Claude allowance may go in one day. Kept next to the app, like /settings,
// so restarts and other projects share one count
use serde_json::{Value, json};

const START: u8 = 15;

pub struct Limiter {
    /// points of the weekly allowance a day, None is off
    percent: Option<u8>,
    day: String,
    /// when today's counting began, use before it can't be seen
    since: String,
    used: u32,
    /// the highest weekly figure seen this week and when that week ends
    week: Option<(u8, u64)>,
    warned: bool,
}

impl Limiter {
    /// `now` is chat::stamp(), local time, so the day turns at midnight
    pub fn from_json(saved: &Value, now: &str) -> Self {
        let day = now.get(..10).unwrap_or(now);
        let percent = match saved.get("percent") {
            Some(Value::Null) => None,
            found => Some(found.and_then(Value::as_u64).filter(|n| (1..=100).contains(n)).map_or(START, |n| n as u8)),
        };
        let mut limiter = Self { percent, day: day.into(), since: String::new(), used: 0, week: None, warned: false };
        if saved["day"] == day {
            limiter.since = saved["since"].as_str().unwrap_or("").into();
            limiter.used = saved["used"].as_u64().unwrap_or(0) as u32;
            limiter.week = saved["week"].as_u64().map(|w| (w.min(100) as u8, saved["resets"].as_u64().unwrap_or(0)));
            limiter.warned = saved["warned"].as_bool().unwrap_or(false);
        }
        limiter
    }

    pub fn to_json(&self) -> Value {
        json!({"percent": self.percent, "day": self.day, "since": self.since, "used": self.used, "week": self.week.map(|w| w.0), "resets": self.week.map(|w| w.1), "warned": self.warned})
    }

    /// No figure yet today
    pub fn unread(&self) -> bool {
        self.week.is_none()
    }

    /// A new weekly figure. Returns the warning, once a day, when 80% of the limit is gone
    pub fn read(&mut self, week: u8, resets: u64, now: &str) -> Option<String> {
        match self.week {
            None => {
                self.since = now.get(11..16).unwrap_or("").replace('-', ":");
                self.week = Some((week, resets));
            }
            Some((last, ends)) => {
                // a new week starts from nothing, so all of its figure is new use
                if (ends != 0 && resets > ends + 3600) || week.saturating_add(5) < last {
                    self.used += u32::from(week);
                    self.week = Some((week, resets));
                } else if week > last {
                    self.used += u32::from(week - last);
                    self.week = Some((week, resets.max(ends)));
                }
            }
        }
        let limit = u32::from(self.percent?);
        if self.warned || self.used * 100 < limit * 80 {
            return None;
        }
        self.warned = true;
        Some(format!("daily Claude limit: {} of {limit} used. /limiter changes it", self.used))
    }

    /// Why no new Claude turn may start
    pub fn reached(&self) -> Option<String> {
        let limit = self.percent?;
        (self.used >= u32::from(limit)).then(|| format!("daily Claude limit reached ({} of {limit}), /limiter raises it or turns it off", self.used))
    }

    /// Fail-closed gate for automatic Claude selection and climbing: refuses when usage is unknown or reserve reached
    pub fn auto_allowed(&self) -> Result<(), String> {
        if self.unread() {
            return Err("Claude usage is unknown, so autopilot will not pick Claude automatically".into());
        }
        if let Some(why) = self.reached() {
            return Err(why);
        }
        if self.week.is_some_and(|(used, _)| used >= 100) {
            return Err("weekly Claude allowance is used up".into());
        }
        Ok(())
    }

    /// 1 to 100 or off, anything else changes nothing
    pub fn set(&mut self, word: &str) -> bool {
        let percent = if word.eq_ignore_ascii_case("off") {
            None
        } else {
            match word.parse::<u8>() {
                Ok(n @ 1..=100) => Some(n),
                _ => return false,
            }
        };
        (self.percent, self.warned) = (percent, false);
        true
    }

    pub fn status(&self) -> String {
        let limit = self.percent.map_or("off".to_string(), |n| format!("{n}% of your weekly Claude allowance a day"));
        let used = if self.unread() { "nothing counted yet today".to_string() } else { format!("used today: {}%, counted since {}", self.used, self.since) };
        format!("daily Claude limit: {limit}. {used}. It starts again at midnight, use outside Zwake before the counting began is not seen")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONDAY: &str = "2026-12-07_09-30-00";
    const TUESDAY: &str = "2026-12-08_08-00-00";

    #[test]
    fn counts_the_rises_warns_once_and_stops_at_the_limit() {
        let mut l = Limiter::from_json(&Value::Null, MONDAY);
        assert!(l.unread() && l.reached().is_none() && l.status().contains("15%"));
        assert!(l.read(40, 1000, MONDAY).is_none(), "the first figure of a day is where counting starts");
        assert!(l.read(51, 1000, MONDAY).is_none());
        assert!(l.read(52, 1000, MONDAY).is_some(), "12 of 15 is 80%");
        assert!(l.read(50, 1000, MONDAY).is_none() && l.reached().is_none(), "a small drop counts nothing");
        l.read(55, 1000, MONDAY);
        assert!(l.reached().is_some() && l.status().contains("since 09:30"), "{}", l.status());
        assert!(Limiter::from_json(&l.to_json(), MONDAY).reached().is_some(), "a restart keeps the count");
        let next = Limiter::from_json(&l.to_json(), TUESDAY);
        assert!(next.unread() && next.reached().is_none(), "a new day starts over");
    }

    #[test]
    fn a_new_week_adds_what_it_shows() {
        let mut l = Limiter::from_json(&Value::Null, MONDAY);
        l.read(90, 1000, MONDAY);
        l.read(4, 605_800, MONDAY);
        assert_eq!(l.used, 4);
        l.read(10, 605_800, MONDAY);
        assert_eq!(l.used, 10);
        let mut unknown_end = Limiter::from_json(&Value::Null, MONDAY);
        unknown_end.read(90, 0, MONDAY);
        unknown_end.read(3, 0, MONDAY);
        assert_eq!(unknown_end.used, 3);
    }

    #[test]
    fn only_1_to_100_or_off_change_it() {
        let mut l = Limiter::from_json(&Value::Null, MONDAY);
        for bad in ["0", "101", "-3", "20%", "ten", ""] {
            assert!(!l.set(bad), "{bad}");
        }
        assert_eq!(l.percent, Some(15));
        assert!(l.set("20") && Limiter::from_json(&l.to_json(), TUESDAY).percent == Some(20));
        assert!(l.set("OFF") && Limiter::from_json(&l.to_json(), TUESDAY).percent.is_none());
    }

    #[test]
    fn auto_allowed_fails_closed_when_usage_unknown_or_reserve_reached() {
        let mut l = Limiter::from_json(&Value::Null, MONDAY);
        assert!(l.auto_allowed().is_err(), "unknown usage must refuse automatic Claude");
        l.set("off");
        assert!(l.auto_allowed().is_err(), "even with /limiter off, unknown usage refuses");
        l.set("15");
        l.read(20, 1000, MONDAY);
        assert!(l.auto_allowed().is_ok());
        l.read(35, 1000, MONDAY);
        assert!(l.auto_allowed().is_err(), "reached daily reserve refuses");
        let mut full = Limiter::from_json(&Value::Null, MONDAY);
        full.set("off");
        full.read(100, 1000, MONDAY);
        assert!(full.auto_allowed().is_err(), "100% weekly used refuses");
    }
}
