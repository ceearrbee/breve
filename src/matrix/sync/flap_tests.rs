use super::*;

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

#[test]
fn lone_offline_does_not_pause() {
    let mut d = SyncFlapDetector::default();
    let t0 = Instant::now();
    assert_eq!(d.on_offline(t0), None);
    assert_eq!(d.on_offline(t0 + secs(5)), None);
}

#[test]
fn offline_flap_trips_after_threshold() {
    let mut d = SyncFlapDetector::default();
    let t0 = Instant::now();
    assert_eq!(d.on_offline(t0), None);
    assert_eq!(d.on_offline(t0 + secs(2)), None);
    assert_eq!(d.on_offline(t0 + secs(4)), Some(secs(30)));
}

#[test]
fn repeated_spirals_escalate_and_cap() {
    let mut d = SyncFlapDetector::default();
    let mut now = Instant::now();
    let trip = |d: &mut SyncFlapDetector, now: &mut Instant| {
        let mut pause = None;
        for _ in 0..FLAP_THRESHOLD {
            *now += secs(2);
            pause = d.on_offline(*now);
        }
        pause.expect("threshold entries must trip")
    };
    let expected = [30, 60, 120, 240, 300, 300];
    for want in expected {
        assert_eq!(trip(&mut d, &mut now), secs(want));
    }
}

#[test]
fn stability_gap_resets_escalation() {
    let mut d = SyncFlapDetector::default();
    let t0 = Instant::now();
    for i in 0..3 {
        d.on_offline(t0 + secs(i * 2));
    }
    // Quiet longer than STABLE_AFTER, then a fresh spiral starts again at 30s.
    let t1 = t0 + secs(200);
    assert_eq!(d.on_offline(t1), None);
    assert_eq!(d.on_offline(t1 + secs(2)), None);
    assert_eq!(d.on_offline(t1 + secs(4)), Some(secs(30)));
}

#[test]
fn slow_offline_entries_never_trip() {
    let mut d = SyncFlapDetector::default();
    let t0 = Instant::now();
    for i in 0..6 {
        assert_eq!(d.on_offline(t0 + secs(i * 31)), None);
    }
}

// Stability counts from the end of the pause.
#[test]
fn escalation_survives_pause() {
    let mut d = SyncFlapDetector::default();
    let mut now = Instant::now();
    let trip = |d: &mut SyncFlapDetector, now: &mut Instant| {
        let mut pause = None;
        for _ in 0..FLAP_THRESHOLD {
            *now += secs(2);
            pause = d.on_offline(*now);
        }
        pause.expect("threshold entries must trip")
    };
    assert_eq!(trip(&mut d, &mut now), secs(30));
    now += secs(30); // sync paused; flap resumes right after
    assert_eq!(trip(&mut d, &mut now), secs(60));
    now += secs(60); // a pause longer than STABLE_AFTER still escalates
    assert_eq!(trip(&mut d, &mut now), secs(120));
    now += secs(120);
    assert_eq!(trip(&mut d, &mut now), secs(240));
}

#[test]
fn stability_after_pause_resets() {
    let mut d = SyncFlapDetector::default();
    let mut now = Instant::now();
    for _ in 0..FLAP_THRESHOLD {
        now += secs(2);
        d.on_offline(now);
    }
    now += secs(30) + STABLE_AFTER + secs(1);
    let mut pause = None;
    for _ in 0..FLAP_THRESHOLD {
        now += secs(2);
        pause = d.on_offline(now);
    }
    assert_eq!(pause, Some(secs(30)));
}

#[test]
fn terminal_pause_starts_small() {
    let mut d = SyncFlapDetector::default();
    let t0 = Instant::now();
    assert_eq!(d.on_terminal(t0), secs(2));
    assert_eq!(d.on_terminal(t0 + secs(5)), secs(4));
    assert_eq!(d.on_terminal(t0 + secs(10)), secs(8));
    assert_eq!(d.on_terminal(t0 + secs(500)), secs(2));
}

#[test]
fn huge_trip_count_no_overflow() {
    for trips in [20, 100, u32::MAX] {
        assert_eq!(escalated(SPIRAL_BASE_PAUSE, trips), MAX_SYNC_PAUSE);
        assert_eq!(escalated(TERMINAL_BASE_PAUSE, trips), MAX_SYNC_PAUSE);
    }
}
