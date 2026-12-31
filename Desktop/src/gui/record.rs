use powerz_link::protocol::Sample;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopRule {
    pub enabled: bool,
    pub milliamps: u32,
    pub seconds: u32,
}

impl Default for StopRule {
    fn default() -> Self {
        Self {
            enabled: false,
            milliamps: 200,
            seconds: 30,
        }
    }
}

impl StopRule {
    pub fn restore(line: &str) -> Option<Self> {
        let mut fields = line.split(',');
        let enabled = fields.next()?.parse().ok()?;
        let milliamps = fields.next()?.parse().ok()?;
        let seconds = fields.next()?.parse().ok()?;
        if !(1..=10000).contains(&milliamps)
            || !(1..=3600).contains(&seconds)
            || fields.next().is_some()
        {
            return None;
        }
        Some(Self {
            enabled,
            milliamps,
            seconds,
        })
    }
    pub fn setting(self) -> String {
        format!("{},{},{}", self.enabled, self.milliamps, self.seconds)
    }
}

#[derive(Default, Clone, Copy)]
pub struct StopTimer {
    pub rule: StopRule,
    prev: Option<u32>,
    armed: bool,
    low_since: Option<u32>,
}

impl StopTimer {
    pub fn new(rule: StopRule) -> Self {
        Self {
            rule,
            ..Default::default()
        }
    }

    pub fn interrupt(&mut self) {
        *self = Self::new(self.rule);
    }

    pub fn observe(&mut self, sample: Sample) -> bool {
        if !self.rule.enabled {
            return false;
        }
        let t = sample.t_ms;
        if self.prev.is_some_and(|prev| t < prev || t - prev > 2000) {
            self.interrupt();
        }
        self.prev = Some(t);
        if sample.ibus_ua.unsigned_abs() >= self.rule.milliamps * 1000 {
            self.armed = true;
            self.low_since = None;
        } else if self.armed {
            let start = self.low_since.get_or_insert(t);
            return t - *start >= self.rule.seconds * 1000;
        }
        false
    }

    pub fn remaining(&self) -> Option<u32> {
        let elapsed = self.prev?.saturating_sub(self.low_since?);
        Some(self.rule.seconds.saturating_sub(elapsed / 1000))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(t_ms: u32, ibus_ua: i32) -> Sample {
        Sample {
            t_ms,
            vbus_uv: 5_000_000,
            ibus_ua,
            flags: 1,
        }
    }

    #[test]
    fn threshold_is_armed_by_load_and_requires_continuous_time() {
        let rule = StopRule {
            enabled: true,
            seconds: 2,
            ..Default::default()
        };
        let mut timer = StopTimer::new(rule);
        for t in 0..8 {
            assert!(!timer.observe(sample(t * 1000, 0)));
        }
        for (t, a) in [
            (8000, -200000),
            (9000, 120000),
            (10000, 0),
            (10500, -300000),
            (11000, 100000),
        ] {
            assert!(!timer.observe(sample(t, a)));
        }
        assert_eq!(timer.remaining(), Some(2));
        assert!(!timer.observe(sample(12999, 0)));
        assert!(timer.observe(sample(13000, 0)));
        assert_eq!(timer.remaining(), Some(0));
        assert_eq!(StopRule::restore(&rule.setting()), Some(rule));
        assert!(StopRule::restore("true,0,0").is_none());
    }

    #[test]
    fn gaps_and_disconnects_cannot_end_a_record() {
        let mut timer = StopTimer::new(StopRule {
            enabled: true,
            seconds: 1,
            ..Default::default()
        });
        for t in 0..110000 {
            assert!(!timer.observe(sample(t, 500000)));
        }
        assert!(!timer.observe(sample(110000, 0)));
        assert!(!timer.observe(sample(115000, 0)));
        assert!(timer.remaining().is_none());
        assert!(!timer.observe(sample(115100, 500000)));
        assert!(!timer.observe(sample(115200, 0)));
        timer.interrupt();
        assert!(!timer.observe(sample(116200, 0)));
        assert!(timer.remaining().is_none());
        assert!(!StopTimer::default().observe(sample(0, i32::MIN)));
    }
}
