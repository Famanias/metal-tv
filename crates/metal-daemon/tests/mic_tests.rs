use metal_daemon::mic::MicGate;

const RATE: usize = 48_000;

/// A stereo 200 Hz tone, processed in 20 ms blocks like the recorder does.
fn run(gate: &mut MicGate, amp: f32, ms: usize, threshold: Option<f32>, held: Option<bool>) -> Vec<f32> {
    let mut out: Vec<f32> = (0..RATE * ms / 1000)
        .flat_map(|i| {
            let s = amp * (i as f32 * 200.0 * std::f32::consts::TAU / RATE as f32).sin();
            [s, s]
        })
        .collect();
    for block in out.chunks_mut(RATE / 50 * 2) {
        gate.process(block, 2, threshold, held);
    }
    out
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |m, s| m.max(s.abs()))
}

/// Largest step between neighbouring samples of one channel. A click is a big one.
fn biggest_step(samples: &[f32]) -> f32 {
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    left.windows(2).fold(0.0, |m, w| m.max((w[1] - w[0]).abs()))
}

#[test]
fn gate_silences_noise_passes_speech_and_never_clicks() {
    let threshold = Some(10f32.powf(-50.0 / 20.0));
    let mut gate = MicGate::new(RATE as u32);

    let noise = run(&mut gate, 0.001, 500, threshold, None);
    assert_eq!(peak(&noise), 0.0, "-60 dB is below the gate");

    let speech = run(&mut gate, 0.2, 500, threshold, None);
    let settled = &speech[RATE / 50..];
    assert!((peak(settled) - 0.2).abs() < 0.001, "speech is untouched");

    // Quiet between words stays open for a moment, then fades out fully.
    let tail = run(&mut gate, 0.002, 1000, threshold, None);
    assert!(peak(&tail[..RATE / 5]) > 0.0019, "still open 100 ms later");
    assert_eq!(peak(&tail[tail.len() - RATE / 5..]), 0.0);

    let all: Vec<f32> = [noise, speech, tail].concat();
    let own_step = 0.2 * 200.0 * std::f32::consts::TAU / RATE as f32;
    assert!(biggest_step(&all) < own_step * 1.5, "got {}", biggest_step(&all));
}

#[test]
fn push_to_talk_records_only_while_held_and_fades_at_the_edges() {
    let mut gate = MicGate::new(RATE as u32);
    let before = run(&mut gate, 0.2, 300, None, Some(false));
    assert_eq!(peak(&before), 0.0);
    let held = run(&mut gate, 0.2, 300, None, Some(true));
    assert!((peak(&held) - 0.2).abs() < 0.001);
    let after = run(&mut gate, 0.2, 600, None, Some(false));
    assert!(peak(&after[..RATE / 10]) > 0.19, "the end of a word isn't cut off");
    assert_eq!(peak(&after[after.len() - RATE / 5..]), 0.0);

    let own_step = 0.2 * 200.0 * std::f32::consts::TAU / RATE as f32;
    assert!(biggest_step(&[before, held, after].concat()) < own_step * 1.5);
}

#[test]
fn nothing_changes_with_both_turned_off() {
    let mut gate = MicGate::new(RATE as u32);
    run(&mut gate, 0.001, 20, None, None);
    let quiet = run(&mut gate, 0.001, 100, None, None);
    assert!((peak(&quiet) - 0.001).abs() < 1e-6);
}
