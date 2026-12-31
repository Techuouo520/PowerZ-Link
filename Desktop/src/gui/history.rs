use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use powerz_link::protocol::{Frame, HEADER_LEN, Kind, Sample, SampleBatch};

const RAW_LIMIT: usize = 120_000;
const SUMMARY_LIMIT: usize = 36_000;

pub fn values(s: Sample) -> [f64; 3] {
    let v = f64::from(s.vbus_uv) / 1e6;
    let a = f64::from(s.ibus_ua) / 1e6;
    [v, a, (v * a).abs()]
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Totals {
    pub mah: f64,
    pub wh: f64,
    pub seconds: f64,
}

impl Totals {
    fn add(&mut self, previous: Sample, sample: Sample) {
        let dt = f64::from(sample.t_ms.saturating_sub(previous.t_ms)) / 1000.;
        if dt == 0. || dt > 2. {
            return;
        }
        let [_, a0, p0] = values(previous);
        let [_, a1, p1] = values(sample);
        self.mah += (a0.abs() + a1.abs()) * dt / 7.2;
        self.wh += (p0 + p1) * dt / 7200.;
        self.seconds += dt;
    }

    pub fn between(self, other: Self) -> Self {
        Self {
            mah: (self.mah - other.mah).abs(),
            wh: (self.wh - other.wh).abs(),
            seconds: (self.seconds - other.seconds).abs(),
        }
    }
}

#[derive(Clone, Copy)]
struct Reading {
    sample: Sample,
    totals: Totals,
}

#[derive(Clone, Copy, Debug)]
pub struct Bin {
    pub time: f64,
    pub low: [f64; 3],
    pub high: [f64; 3],
    pub avg: [f64; 3],
    pub count: u64,
    pub totals: Totals,
}

impl Bin {
    fn new(t: f64, v: [f64; 3], totals: Totals) -> Self {
        Self {
            time: t,
            low: v,
            high: v,
            avg: v,
            count: 1,
            totals,
        }
    }

    fn merge(&mut self, other: &Self) {
        self.count += other.count;
        let weight = other.count as f64 / self.count as f64;
        self.time += (other.time - self.time) * weight;
        self.totals.mah += (other.totals.mah - self.totals.mah) * weight;
        self.totals.wh += (other.totals.wh - self.totals.wh) * weight;
        self.totals.seconds += (other.totals.seconds - self.totals.seconds) * weight;
        for i in 0..3 {
            self.low[i] = self.low[i].min(other.low[i]);
            self.high[i] = self.high[i].max(other.high[i]);
            self.avg[i] += (other.avg[i] - self.avg[i]) * weight;
        }
    }
}

#[derive(Default)]
pub struct History {
    raw: VecDeque<Reading>,
    pub totals: Totals,
    interrupted: bool,
    bins: Vec<Bin>,
    width_ms: u64,
    pub stats: Option<Bin>,
    pub start: u32,
}

impl History {
    pub fn interrupt(&mut self) {
        self.interrupted = true;
    }

    pub fn push(&mut self, sample: Sample) {
        if self.raw.back().is_some_and(|s| sample.t_ms < s.sample.t_ms) {
            *self = Self::default();
        }
        if self.raw.is_empty() {
            self.start = sample.t_ms;
            self.width_ms = 100;
        }
        if !self.interrupted
            && let Some(previous) = self.latest()
        {
            self.totals.add(previous, sample);
        }
        self.interrupted = false;
        if self.raw.len() >= RAW_LIMIT {
            self.raw.pop_front();
        }
        self.raw.push_back(Reading {
            sample,
            totals: self.totals,
        });
        let elapsed = sample.t_ms.saturating_sub(self.start);
        let value = Bin::new(f64::from(elapsed) / 1000.0, values(sample), self.totals);
        if let Some(s) = &mut self.stats {
            s.merge(&value);
        } else {
            self.stats = Some(value);
        }
        if let Some(last) = self.bins.last_mut()
            && (last.time * 1000.0).round() as u64 / self.width_ms
                == u64::from(elapsed) / self.width_ms
        {
            last.merge(&value);
            return;
        }
        self.bins.push(value);
        if self.bins.len() > SUMMARY_LIMIT {
            self.width_ms *= 2;
            let mut end = 0;
            for index in 0..self.bins.len() {
                let item = self.bins[index];
                let key = |b: Bin| (b.time * 1000.0).round() as u64 / self.width_ms;
                if end > 0 && key(self.bins[end - 1]) == key(item) {
                    self.bins[end - 1].merge(&item);
                } else {
                    self.bins[end] = item;
                    end += 1;
                }
            }
            self.bins.truncate(end);
        }
    }

    pub fn latest(&self) -> Option<Sample> {
        self.raw.back().map(|r| r.sample)
    }

    pub fn seconds(&self, t_ms: u32) -> f64 {
        f64::from(t_ms.saturating_sub(self.start)) / 1000.0
    }

    pub fn duration(&self) -> f64 {
        self.latest().map_or(0.0, |s| self.seconds(s.t_ms))
    }

    pub fn raw_window(&self, from: f64, to: f64) -> std::io::Result<Vec<Sample>> {
        let first = self
            .raw
            .front()
            .ok_or_else(|| io::Error::other("没有采样数据"))?;
        if self.seconds(first.sample.t_ms) > from + 0.000_001 {
            return Err(io::Error::other(format!(
                "原始数据从 {:.3} s 开始，请缩小范围或回放记录",
                self.seconds(first.sample.t_ms)
            )));
        }
        let start = self
            .raw
            .partition_point(|s| self.seconds(s.sample.t_ms) < from - 0.000_001);
        let data: Vec<_> = self
            .raw
            .iter()
            .skip(start)
            .take_while(|s| self.seconds(s.sample.t_ms) <= to + 0.000_001)
            .map(|r| r.sample)
            .collect();
        if data.is_empty() {
            return Err(io::Error::other("所选区间没有采样点"));
        }
        Ok(data)
    }

    fn neighbors(&self, time: f64) -> [Option<Bin>; 2] {
        if self
            .raw
            .front()
            .is_some_and(|s| self.seconds(s.sample.t_ms) <= time)
        {
            let pos = self
                .raw
                .partition_point(|s| self.seconds(s.sample.t_ms) < time);
            let sample = |i| {
                self.raw.get(i).map(|s: &Reading| {
                    Bin::new(self.seconds(s.sample.t_ms), values(s.sample), s.totals)
                })
            };
            let before = pos.checked_sub(1).and_then(sample).or_else(|| {
                let first = self.seconds(self.raw.front()?.sample.t_ms);
                let index = self.bins.partition_point(|b| b.time < first);
                self.bins.get(index.checked_sub(1)?).copied()
            });
            return [before, sample(pos)];
        }
        let pos = self.bins.partition_point(|b| b.time < time);
        [
            pos.checked_sub(1).and_then(|i| self.bins.get(i)).copied(),
            self.bins.get(pos).copied(),
        ]
    }

    pub fn nearest(&self, time: f64) -> Option<Bin> {
        self.neighbors(time)
            .into_iter()
            .flatten()
            .min_by(|a, b| (a.time - time).abs().total_cmp(&(b.time - time).abs()))
    }

    pub fn minimum_span(&self, pivot: f64) -> f64 {
        const INTERVALS: usize = 20;
        let around = |pos: usize, len: usize| {
            let start = pos
                .saturating_sub(INTERVALS / 2)
                .min(len.saturating_sub(INTERVALS + 1));
            (start, (start + INTERVALS).min(len.saturating_sub(1)))
        };
        let span = if self
            .raw
            .front()
            .is_some_and(|s| self.seconds(s.sample.t_ms) <= pivot)
        {
            let pos = self
                .raw
                .partition_point(|s| self.seconds(s.sample.t_ms) < pivot);
            let (a, b) = around(pos, self.raw.len());
            f64::from(self.raw[b].sample.t_ms - self.raw[a].sample.t_ms) / 1000.
        } else if !self.bins.is_empty() {
            let pos = self.bins.partition_point(|b| b.time < pivot);
            let (a, b) = around(pos, self.bins.len());
            self.bins[b].time - self.bins[a].time
        } else {
            0.
        };
        span.max(0.1)
    }

    pub fn trace(&self, left: f64, right: f64, columns: usize) -> Vec<Bin> {
        let mut visible = self.plot(left, right, columns);
        if visible.is_empty() {
            return visible;
        }
        // Keep the two crossing segments for the plot clipper, outside the pixel buckets.
        if visible[0].time > left
            && let Some(before) = self.neighbors(left)[0]
        {
            visible.insert(0, before);
        }
        if visible.last().is_some_and(|b| b.time < right)
            && let Some(after) = self.neighbors(right)[1]
        {
            visible.push(after);
        }
        visible
    }

    pub fn plot(&self, left: f64, right: f64, columns: usize) -> Vec<Bin> {
        if right <= left || columns == 0 {
            return Vec::new();
        }
        let columns = columns.min(4096);
        let mut out: Vec<Bin> = Vec::with_capacity(columns);
        let mut last = None;
        let mut push = |bin: Bin| {
            let key =
                (((bin.time - left) * columns as f64 / (right - left)) as usize).min(columns - 1);
            if last == Some(key)
                && let Some(prev) = out.last_mut()
            {
                prev.merge(&bin);
            } else {
                out.push(bin);
                last = Some(key);
            }
        };
        let raw_start = self
            .raw
            .front()
            .map_or(0.0, |sample| self.seconds(sample.sample.t_ms));
        let use_raw = (right - left) * 1000.0 / (columns as f64) < self.width_ms as f64 * 3.0;
        if !use_raw || left < raw_start {
            let end = if use_raw { right.min(raw_start) } else { right };
            let first = self.bins.partition_point(|b| b.time < left);
            for bin in self.bins[first..]
                .iter()
                .take_while(|b| b.time <= end && (!use_raw || b.time < raw_start))
            {
                push(*bin);
            }
        }
        if use_raw && right >= raw_start {
            let first = self
                .raw
                .partition_point(|s| self.seconds(s.sample.t_ms) < left);
            for s in self
                .raw
                .iter()
                .skip(first)
                .take_while(|s| self.seconds(s.sample.t_ms) <= right)
            {
                push(Bin::new(
                    self.seconds(s.sample.t_ms),
                    values(s.sample),
                    s.totals,
                ));
            }
        }
        out
    }
}

pub fn read_log(path: &Path, mut consume: impl FnMut(Frame) -> io::Result<()>) -> io::Result<()> {
    let mut input = BufReader::new(File::open(path)?);
    let mut seen = false;
    loop {
        let mut header = [0u8; HEADER_LEN];
        if input.read(&mut header[..1])? == 0 {
            break;
        }
        input.read_exact(&mut header[1..])?;
        let size = u16::from_le_bytes([header[6], header[7]]) as usize;
        let mut bytes = Vec::with_capacity(HEADER_LEN + size);
        bytes.extend_from_slice(&header);
        bytes.resize(HEADER_LEN + size, 0);
        input.read_exact(&mut bytes[HEADER_LEN..])?;
        let frame = Frame::decode(&bytes).map_err(io::Error::other)?;
        seen |= frame.kind == Kind::Samples;
        consume(frame)?;
    }
    if seen {
        Ok(())
    } else {
        Err(io::Error::other("没有采样数据"))
    }
}

pub enum CsvSource {
    Recording(PathBuf, Option<(f64, f64)>),
    Samples { start: u32, data: Vec<Sample> },
}

impl CsvSource {
    pub fn write(self, output: &Path, reverse: bool) -> io::Result<()> {
        let mut file = BufWriter::new(File::create_new(output)?);
        self.write_to(&mut file, reverse)?;
        file.flush()
    }

    fn write_to(self, file: &mut impl Write, reverse: bool) -> io::Result<()> {
        writeln!(file, "time_s,voltage_V,current_A,power_W")?;
        let mut write = |sample: Sample, time: f64| {
            let [v, mut a, w] = values(sample);
            if reverse {
                a = -a;
            }
            writeln!(file, "{time:.3},{v:.6},{a:.6},{w:.6}")
        };
        match self {
            Self::Samples { start, data } => {
                for s in data {
                    write(s, f64::from(s.t_ms.saturating_sub(start)) / 1000.)?;
                }
            }
            Self::Recording(path, window) => {
                let mut start = None;
                let mut count = 0;
                read_log(&path, |frame| {
                    if frame.kind == Kind::Samples {
                        for s in SampleBatch::decode(&frame.payload)
                            .map_err(io::Error::other)?
                            .samples
                        {
                            let time =
                                f64::from(s.t_ms.saturating_sub(*start.get_or_insert(s.t_ms)))
                                    / 1000.;
                            if window
                                .is_none_or(|(a, b)| time >= a - 0.000_001 && time <= b + 0.000_001)
                            {
                                write(s, time)?;
                                count += 1;
                            }
                        }
                    }
                    Ok(())
                })?;
                if count == 0 {
                    return Err(io::Error::other("所选区间没有采样点"));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub fn export_csv(input: &Path, output: &Path, reverse: bool) -> io::Result<()> {
    CsvSource::Recording(input.into(), None).write(output, reverse)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(ms: u32, current: i32) -> Sample {
        Sample {
            t_ms: ms,
            vbus_uv: 5_000_000,
            ibus_ua: current,
            flags: 1,
        }
    }

    #[test]
    fn integrates_real_intervals_and_excludes_idle_gaps() {
        let mut h = History::default();
        for (t, i) in [(500, -1_000_000), (1000, -2_000_000), (2500, -2_000_000)] {
            h.push(point(t, i));
        }
        assert!((h.totals.mah - 3.75 / 3.6).abs() < 1e-10);
        assert!((h.totals.wh - 18.75 / 3600.).abs() < 1e-10);
        let (a, b) = (h.nearest(2.).unwrap(), h.nearest(0.5).unwrap());
        let diff = b.totals.between(a.totals);
        assert!((diff.wh - 15. / 3600.).abs() < 1e-10);
        assert_eq!(diff.seconds, 1.5);
        h.interrupt();
        h.push(point(3300, 1_000_000));
        h.push(point(8300, 1_000_000));
        assert_eq!(h.totals.seconds, 2.);
        h.push(point(8800, 1_000_000));
        assert_eq!(h.totals.seconds, 2.5);
        h.push(point(0, 3_000_000));
        assert_eq!(h.totals.seconds, 0.);
        assert_eq!(h.totals.wh, 0.);
    }

    #[test]
    fn window_export_keeps_original_time_and_snapshot() {
        let mut h = History::default();
        for n in 0..10 {
            h.push(point(3000 + n * 125, -2_000_000));
        }
        let mut output = Vec::new();
        let source = CsvSource::Samples {
            start: h.start,
            data: h.raw_window(0.25, 0.5).unwrap(),
        };
        h.push(point(4300, 2_000_000));
        source.write_to(&mut output, true).unwrap();
        let csv = String::from_utf8(output).unwrap();
        let rows = csv.lines().collect::<Vec<_>>();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[1], "0.250,5.000000,2.000000,10.000000");
        assert_eq!(rows[3], "0.500,5.000000,2.000000,10.000000");
    }

    #[test]
    fn zoom_limit_tracks_sampling_and_keeps_border_segments() {
        for (step, expected) in [(500, 10.), (100, 2.), (20, 0.4), (1, 0.1)] {
            let mut h = History::default();
            for n in 0..300 {
                h.push(Sample {
                    t_ms: 500 + n * step,
                    vbus_uv: 5_000_000,
                    ibus_ua: 10_000,
                    flags: 1,
                });
            }
            let left = f64::from(step) * 0.0505;
            let right = left + expected;
            assert_eq!(h.minimum_span(left), expected);
            let trace = h.trace(left, right, 800);
            assert!(trace.len() >= 22);
            assert!(trace[0].time < left && trace[1].time >= left);
            assert!(trace[trace.len() - 1].time > right && trace[trace.len() - 2].time <= right);
            assert_eq!(h.plot(left, right, 800).len() + 2, trace.len());
            assert_eq!(h.stats.map(|s| s.count), Some(300));
        }
    }

    #[test]
    fn spike_direction_and_long_history() {
        let mut history = History::default();
        for i in 0..130_000 {
            history.push(Sample {
                t_ms: i * 33,
                vbus_uv: if i == 8 { 20_000_000 } else { 5_000_000 },
                ibus_ua: -2_000_000,
                flags: 1,
            });
        }
        let full = history.plot(0.0, history.duration(), 400);
        assert!(full.len() <= 400);
        assert_eq!(full.iter().map(|b| b.count).sum::<u64>(), 130_000);
        assert_eq!(full[0].high[2], 40.0);
        assert_eq!(full[0].low[1], -2.0);
        assert!(history.bins.len() <= SUMMARY_LIMIT);
        assert!(history.raw_window(0., 1.).is_err());
        let a = history.nearest(10.).unwrap();
        let b = history.nearest(2800.).unwrap();
        let span = a.totals.between(b.totals);
        assert!((span.wh - 10. * (b.time - a.time) / 3600.).abs() < 1e-7);
        assert!(history.minimum_span(2.) > 3.);
        assert!(history.minimum_span(history.duration()) < 1.);
        assert!(
            history
                .plot(history.duration() - 10.0, history.duration(), 600)
                .iter()
                .all(|b| b.high[2] == 10.0)
        );
    }
}
