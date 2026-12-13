//! Recording levels (0..1), the 100 points of the message, and the time on the bar.

use std::time::Duration;

// Quietest level that still shows, in dB. Quieter reads as silence.
const FLOOR_DB: f64 = -60.0;
/// Waveform points a message has (MSC1767).
pub(crate) const POINTS: usize = 100;
// A recording shorter than this is an accidental press and isn't sent.
const SHORTEST: Duration = Duration::from_secs(1);
pub(crate) const LONGEST: Duration = Duration::from_mins(15);

/// Silence and a value that isn't a number are 0.
pub(crate) fn unit_of_db(db: f64) -> f32 {
    if !db.is_finite() || db <= FLOOR_DB {
        return 0.0;
    }
    #[expect(clippy::cast_possible_truncation, reason = "a level in 0..1")]
    let unit = ((db - FLOOR_DB) / -FLOOR_DB).min(1.0) as f32;
    unit
}

/// `levels` as at most `points` values, each the mean of a run. A short recording keeps its levels.
pub(crate) fn resample(levels: &[f32], points: usize) -> Vec<f32> {
    if points == 0 || levels.len() <= points {
        return levels.to_vec();
    }
    (0..points)
        .map(|index| {
            let start = index * levels.len() / points;
            let end = ((index + 1) * levels.len() / points).max(start + 1);
            let run = &levels[start..end];
            #[expect(clippy::cast_precision_loss, reason = "a run of a few levels")]
            let mean = run.iter().sum::<f32>() / run.len() as f32;
            mean
        })
        .collect()
}

pub(crate) use crate::support::time::elapsed_label;

pub(crate) fn too_short(length: Duration) -> bool {
    length < SHORTEST
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{elapsed_label, resample, too_short, unit_of_db, LONGEST, POINTS};

    #[test]
    fn level_height_silence_to_full() {
        assert!((unit_of_db(0.0) - 1.0).abs() < f32::EPSILON);
        assert!((unit_of_db(6.0) - 1.0).abs() < f32::EPSILON);
        assert!((unit_of_db(-30.0) - 0.5).abs() < 1e-6);
        assert!(unit_of_db(-60.0).abs() < f32::EPSILON);
        assert!(unit_of_db(-120.0).abs() < f32::EPSILON);
        assert!(unit_of_db(f64::NEG_INFINITY).abs() < f32::EPSILON);
        assert!(unit_of_db(f64::NAN).abs() < f32::EPSILON);
    }

    #[test]
    fn long_recording_averages_each_run() {
        assert!(resample(&[], POINTS).is_empty());
        assert_eq!(resample(&[0.5; 3], POINTS), [0.5; 3]);
        assert_eq!(resample(&[0.25; POINTS], POINTS).len(), POINTS);
        let rising: Vec<f32> = (0..1000).map(|n| if n < 500 { 0.0 } else { 1.0 }).collect();
        let points = resample(&rising, POINTS);
        assert_eq!(points.len(), POINTS);
        assert!(points[0].abs() < f32::EPSILON);
        assert!((points[POINTS - 1] - 1.0).abs() < f32::EPSILON);
        assert_eq!(resample(&[0.1, 0.2], 0), [0.1, 0.2]);
    }

    #[test]
    fn bar_reads_minutes_and_seconds() {
        assert_eq!(elapsed_label(Duration::ZERO), "0:00");
        assert_eq!(elapsed_label(Duration::from_millis(7_900)), "0:07");
        assert_eq!(elapsed_label(Duration::from_secs(754)), "12:34");
        assert_eq!(elapsed_label(LONGEST), "15:00");
    }

    #[test]
    fn short_press_is_not_message() {
        assert!(too_short(Duration::from_millis(400)));
        assert!(!too_short(Duration::from_secs(1)));
    }
}
