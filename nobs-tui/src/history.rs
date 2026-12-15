use std::time::{SystemTime, UNIX_EPOCH};

use nobs_core::names::Kind;

pub type Points = Vec<(i64, f64)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Series {
    InterfacesUp,
    TrafficIn,
    TrafficOut,
    Good(Kind),
    Firing,
    Silences,
    TimeSeries,
    LogLines,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Device(String, Series),
    Environment(Series),
}

#[derive(Debug, Default)]
pub struct History {
    points: Vec<(Key, Points)>,
}

impl History {
    pub fn fill(&mut self, key: Key, points: Points) {
        match self.points.iter_mut().find(|(held, _)| *held == key) {
            Some((_, held)) => *held = points,
            None => self.points.push((key, points)),
        }
    }

    pub fn push(&mut self, key: Key, at: i64, value: f64) {
        match self.points.iter_mut().find(|(held, _)| *held == key) {
            Some((_, held)) => held.push((at, value)),
            None => self.points.push((key, vec![(at, value)])),
        }
    }

    pub fn trim(&mut self, now: i64, window_minutes: u64) {
        let start = window_start(now, window_minutes);
        for (_, points) in &mut self.points {
            points.retain(|(at, _)| *at >= start);
        }
    }

    pub fn buckets(&self, key: &Key, now: i64, window_minutes: u64, n: usize) -> Vec<Option<f64>> {
        let span = seconds(window_minutes).max(1);
        let start = now.saturating_sub(span);
        let series = match key {
            Key::Device(_, series) | Key::Environment(series) => *series,
        };
        let mut buckets = vec![None; n];
        let mut counts = vec![0.0; n];
        for &(at, value) in self.points(key) {
            if n == 0 || at < start || at > now {
                continue;
            }
            let index =
                ((i128::from(at - start) * n as i128 / i128::from(span)) as usize).min(n - 1);
            counts[index] += 1.0;
            let bucket = &mut buckets[index];
            *bucket = Some(match (series, *bucket) {
                (_, None) => value,
                (Series::LogLines, Some(held)) => held + value,
                (Series::InterfacesUp | Series::Good(_), Some(held)) => f64::min(held, value),
                _ => value,
            });
        }
        if series == Series::LogLines {
            for (bucket, count) in buckets.iter_mut().zip(counts) {
                *bucket = bucket.map(|sum| sum / count);
            }
        }
        buckets
    }

    pub fn total(&self, key: &Key, now: i64, window_minutes: u64) -> Option<f64> {
        let start = window_start(now, window_minutes);
        self.points(key)
            .iter()
            .filter(|(at, _)| (start..=now).contains(at))
            .map(|(_, value)| *value)
            .reduce(|sum, value| sum + value)
    }

    pub fn within(&self, key: &Key, now: i64, window_minutes: u64) -> Points {
        let start = window_start(now, window_minutes);
        self.points(key)
            .iter()
            .filter(|(at, _)| (start..=now).contains(at))
            .copied()
            .collect()
    }

    pub fn last(&self, key: &Key) -> Option<f64> {
        self.points(key).last().map(|(_, value)| *value)
    }

    fn points(&self, key: &Key) -> &[(i64, f64)] {
        self.points
            .iter()
            .find(|(held, _)| held == key)
            .map_or(&[], |(_, points)| points)
    }
}

fn seconds(minutes: u64) -> i64 {
    i64::try_from(minutes.saturating_mul(60)).unwrap_or(i64::MAX)
}

pub fn window_start(now: i64, window_minutes: u64) -> i64 {
    now.saturating_sub(seconds(window_minutes))
}

pub fn since_1970(at: SystemTime) -> i64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |elapsed| {
        i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_793_960_400;

    fn up(device: &str) -> Key {
        Key::Device(device.to_string(), Series::InterfacesUp)
    }

    #[test]
    fn a_fill_replaces_the_points_of_its_key_only() {
        let mut history = History::default();
        history.fill(up("srl1"), vec![(NOW - 60, 4.0), (NOW, 3.0)]);
        history.fill(up("srl2"), vec![(NOW, 2.0)]);

        history.fill(up("srl1"), vec![(NOW, 5.0)]);

        assert_eq!(history.buckets(&up("srl1"), NOW, 1, 1), [Some(5.0)]);
        assert_eq!(history.last(&up("srl1")), Some(5.0));
        assert_eq!(history.last(&up("srl2")), Some(2.0));
    }

    #[test]
    fn a_push_appends_a_point_and_a_new_key_starts_with_it() {
        let mut history = History::default();
        let silences = Key::Environment(Series::Silences);

        history.push(silences.clone(), NOW - 40, 1.0);
        history.push(silences.clone(), NOW, 2.0);

        assert_eq!(
            history.buckets(&silences, NOW, 1, 2),
            [Some(1.0), Some(2.0)]
        );
        assert_eq!(history.last(&silences), Some(2.0));
        assert_eq!(history.last(&Key::Environment(Series::Firing)), None);
    }

    #[test]
    fn trim_drops_the_points_older_than_the_window() {
        let mut history = History::default();
        let firing = Key::Environment(Series::Firing);
        history.fill(
            firing.clone(),
            vec![(NOW - 120, 1.0), (NOW - 60, 2.0), (NOW, 3.0)],
        );

        history.trim(NOW, 1);

        assert_eq!(
            history
                .buckets(&firing, NOW, 10, 20)
                .iter()
                .flatten()
                .count(),
            2
        );
        history.trim(NOW + 30, 1);
        assert_eq!(
            history
                .buckets(&firing, NOW + 30, 10, 20)
                .iter()
                .flatten()
                .count(),
            1
        );
        assert_eq!(history.last(&firing), Some(3.0));
    }

    #[test]
    fn buckets_average_the_log_lines_keep_the_least_of_up_and_good_and_the_last_of_the_rest() {
        let mut history = History::default();
        let points = vec![
            (NOW - 50, 1.0),
            (NOW - 40, 3.0),
            (NOW - 10, 4.0),
            (NOW, 2.0),
        ];
        let keys = [
            Key::Environment(Series::LogLines),
            up("srl1"),
            Key::Device("srl1".to_string(), Series::Good(Kind::Bgp)),
            Key::Device("srl1".to_string(), Series::TrafficIn),
            Key::Environment(Series::TimeSeries),
        ];
        for key in &keys {
            history.fill(key.clone(), points.clone());
        }

        let drawn: Vec<Vec<Option<f64>>> = keys
            .iter()
            .map(|key| history.buckets(key, NOW, 1, 2))
            .collect();

        assert_eq!(
            drawn,
            [
                vec![Some(2.0), Some(3.0)],
                vec![Some(1.0), Some(2.0)],
                vec![Some(1.0), Some(2.0)],
                vec![Some(3.0), Some(2.0)],
                vec![Some(3.0), Some(2.0)],
            ]
        );
    }

    #[test]
    fn equal_log_counts_give_equal_buckets_and_the_total_sums_every_point() {
        let mut history = History::default();
        let lines = Key::Environment(Series::LogLines);
        history.fill(
            lines.clone(),
            (0..60).map(|at| (NOW - 30 * 60 + 30 * at, 5.0)).collect(),
        );

        let drawn = history.buckets(&lines, NOW, 30, 26);

        assert!(drawn.iter().all(|bucket| *bucket == Some(5.0)), "{drawn:?}");
        assert_eq!(history.total(&lines, NOW, 30), Some(300.0));
        assert_eq!(history.total(&up("srl1"), NOW, 30), None);
    }

    #[test]
    fn within_keeps_the_points_of_the_window_with_their_times() {
        let mut history = History::default();
        history.fill(
            up("srl1"),
            vec![
                (NOW - 120, 1.0),
                (NOW - 30, 2.0),
                (NOW, 3.0),
                (NOW + 5, 4.0),
            ],
        );

        assert_eq!(
            history.within(&up("srl1"), NOW, 1),
            [(NOW - 30, 2.0), (NOW, 3.0)]
        );
        assert!(history.within(&up("srl9"), NOW, 1).is_empty());
    }

    #[test]
    fn a_bucket_without_a_point_is_none_and_a_zero_is_kept() {
        let mut history = History::default();
        history.fill(up("srl1"), vec![(NOW - 55, 0.0), (NOW - 5, 2.0)]);

        assert_eq!(
            history.buckets(&up("srl1"), NOW, 1, 4),
            [Some(0.0), None, None, Some(2.0)]
        );
        assert_eq!(history.buckets(&up("srl9"), NOW, 1, 2), [None, None]);
    }

    #[test]
    fn a_wider_window_spreads_the_same_points_over_the_wider_span() {
        let mut history = History::default();
        history.fill(
            up("srl1"),
            vec![(NOW - 50 * 60, 1.0), (NOW - 20 * 60, 2.0), (NOW, 3.0)],
        );

        assert_eq!(
            history.buckets(&up("srl1"), NOW, 30, 3),
            [None, Some(2.0), Some(3.0)]
        );
        assert_eq!(
            history.buckets(&up("srl1"), NOW, 60, 3),
            [Some(1.0), None, Some(2.0)]
        );
    }
}
