use crate::algosynth::SynthPatch;

/// Static metadata for a zero-config 0 KB built-in algorithmic synth preset shipped inside
/// `midistage-core` (pure Rust DSP parameters, zero `.sf2` or audio files).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinSynthSpec {
    pub id: &'static str,
    pub engine: &'static str,
    pub category: &'static str,
    pub label: &'static str,
    pub patch_json: &'static str,
}

const BUILTIN_SYNTHS: &[BuiltinSynthSpec] = &[
    // --- Piano (Physical Modeling) ---
    BuiltinSynthSpec {
        id: "midistage/piano-physical-grand",
        engine: "pluck",
        category: "piano",
        label: "Physical Grand Piano (0 KB Unison Pluck)",
        patch_json: r#"{"version":1,"name":"Physical Grand Piano","engine":"pluck","gain":0.9,"polyphony":24,"stereoSpread":0.35,"pickPosition":0.16,"damping":0.17,"decay":0.9968,"brightness":0.78,"excitationNoise":0.72,"excitationSaw":0.28,"unisonDetuneCents":6,"hammerSoftness":0.72,"bodyResonanceHz":260,"bodyResonanceMix":0.28,"releaseSec":0.32}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/piano-bright-stage",
        engine: "pluck",
        category: "piano",
        label: "Bright Stage Piano (0 KB Unison Pluck)",
        patch_json: r#"{"version":1,"name":"Bright Stage Piano","engine":"pluck","gain":0.9,"polyphony":24,"stereoSpread":0.4,"pickPosition":0.14,"damping":0.13,"decay":0.9962,"brightness":0.88,"excitationNoise":0.68,"excitationSaw":0.32,"unisonDetuneCents":8.5,"hammerSoftness":0.45,"bodyResonanceHz":320,"bodyResonanceMix":0.24,"releaseSec":0.28}"#,
    },
    // --- Guitar (Physical Modeling) ---
    BuiltinSynthSpec {
        id: "midistage/guitar-steel-acoustic",
        engine: "pluck",
        category: "guitar",
        label: "Steel-String Acoustic Guitar (0 KB Unison Pluck)",
        patch_json: r#"{"version":1,"name":"Steel Acoustic Guitar","engine":"pluck","gain":0.88,"polyphony":16,"stereoSpread":0.28,"pickPosition":0.2,"damping":0.22,"decay":0.9958,"brightness":0.86,"excitationNoise":0.8,"excitationSaw":0.2,"unisonDetuneCents":3.5,"hammerSoftness":0.08,"bodyResonanceHz":190,"bodyResonanceMix":0.3,"releaseSec":0.26}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/guitar-electric-clean",
        engine: "pluck",
        category: "guitar",
        label: "Clean Electric Guitar (0 KB Pluck)",
        patch_json: r#"{"version":1,"name":"Clean Electric Guitar","engine":"pluck","gain":0.88,"polyphony":16,"stereoSpread":0.18,"pickPosition":0.18,"damping":0.28,"decay":0.9952,"brightness":0.76,"excitationNoise":0.78,"excitationSaw":0.22,"bodyResonanceHz":420,"bodyResonanceMix":0.18,"releaseSec":0.22}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/pluck-nylon-guitar",
        engine: "pluck",
        category: "guitar",
        label: "Nylon Acoustic Guitar (Karplus-Strong Physical)",
        patch_json: r#"{"version":1,"name":"Nylon Guitar Physical","engine":"pluck","gain":0.88,"polyphony":12,"stereoSpread":0.22,"pickPosition":0.28,"damping":0.36,"decay":0.9945,"brightness":0.68,"excitationNoise":0.88,"excitationSaw":0.12,"bodyResonanceHz":210,"bodyResonanceMix":0.3,"releaseSec":0.3}"#,
    },
    // --- Strings / Bowed Violin (Formant VA) ---
    BuiltinSynthSpec {
        id: "midistage/violin-bowed-solo",
        engine: "subtractive",
        category: "strings",
        label: "Bowed Solo Violin (0 KB Formant VA)",
        patch_json: r#"{"version":1,"name":"Bowed Solo Violin","engine":"subtractive","gain":0.82,"polyphony":12,"stereoSpread":0.22,"osc1Wave":"saw","osc2Wave":"saw","osc2Semitones":0,"osc2DetuneCents":4.5,"osc2Mix":0.38,"noiseMix":0.035,"filterKind":"lowpass","cutoffHz":2050,"resonance":0.24,"filterEnvAmountHz":900,"keyTrack":0.65,"filterEnvelope":{"attackSec":0.14,"decaySec":0.45,"sustainLevel":0.72,"releaseSec":0.26},"lfoRateHz":5.6,"lfoPitchCents":18,"lfoDelaySec":0.26,"bodyFormantHz":520,"bodyFormantMix":0.44,"envelope":{"attackSec":0.11,"decaySec":0.25,"sustainLevel":0.9,"releaseSec":0.24}}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/strings-ensemble",
        engine: "subtractive",
        category: "strings",
        label: "Symphonic Strings Ensemble (0 KB Formant VA)",
        patch_json: r#"{"version":1,"name":"Symphonic Strings","engine":"subtractive","gain":0.8,"polyphony":20,"stereoSpread":0.55,"osc1Wave":"saw","osc2Wave":"saw","osc2Semitones":0,"osc2DetuneCents":13.5,"osc2Mix":0.92,"subMix":0.18,"filterKind":"lowpass","cutoffHz":1750,"resonance":0.18,"filterEnvAmountHz":1100,"keyTrack":0.55,"filterEnvelope":{"attackSec":0.3,"decaySec":0.8,"sustainLevel":0.68,"releaseSec":0.65},"lfoRateHz":4.8,"lfoPitchCents":8.5,"lfoDelaySec":0.32,"bodyFormantHz":410,"bodyFormantMix":0.34,"envelope":{"attackSec":0.24,"decaySec":0.45,"sustainLevel":0.88,"releaseSec":0.65}}"#,
    },
    // --- GM Drum Kits (0 KB Algorithmic Drum DSP) ---
    BuiltinSynthSpec {
        id: "midistage/drum-kit-808",
        engine: "drum_kit",
        category: "drums",
        label: "808 Electronic GM Drum Kit (0 KB DSP)",
        patch_json: r#"{"version":1,"name":"808 Synth Drum Kit","engine":"drum_kit","gain":0.92,"polyphony":16,"stereoSpread":0.2,"punch":1.25,"tone":0.9,"decayScale":1.25,"snareSnap":0.95,"hatBrightness":1.05,"metallicMix":1.15}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/drum-kit-acoustic",
        engine: "drum_kit",
        category: "drums",
        label: "Acoustic-Pop Hybrid GM Drum Kit (0 KB DSP)",
        patch_json: r#"{"version":1,"name":"Acoustic Hybrid Drum Kit","engine":"drum_kit","gain":0.92,"polyphony":16,"stereoSpread":0.25,"punch":1.1,"tone":1.15,"decayScale":0.85,"snareSnap":1.35,"hatBrightness":1.2,"metallicMix":0.85}"#,
    },
    // --- Pad & Virtual Analog Subtractive ---
    BuiltinSynthSpec {
        id: "midistage/va-warm-pad",
        engine: "subtractive",
        category: "synth",
        label: "Warm Analog Pad (VA Subtractive)",
        patch_json: r#"{"version":1,"name":"Warm Analog Pad","engine":"subtractive","gain":0.78,"polyphony":16,"stereoSpread":0.45,"osc1Wave":"saw","osc2Wave":"saw","osc2Semitones":0,"osc2DetuneCents":11,"osc2Mix":0.85,"subMix":0.25,"filterKind":"lowpass","cutoffHz":1100,"resonance":0.22,"filterEnvAmountHz":1400,"keyTrack":0.45,"filterEnvelope":{"attackSec":0.35,"decaySec":1.2,"sustainLevel":0.55,"releaseSec":0.9},"lfoRateHz":1.4,"lfoPitchCents":4.5,"lfoFilterHz":160,"envelope":{"attackSec":0.28,"decaySec":0.8,"sustainLevel":0.82,"releaseSec":0.85}}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/va-analog-bass",
        engine: "subtractive",
        category: "synth",
        label: "Analog Saw Sub Bass (VA Subtractive)",
        patch_json: r#"{"version":1,"name":"Analog Saw Sub Bass","engine":"subtractive","gain":0.88,"polyphony":8,"stereoSpread":0.05,"osc1Wave":"saw","osc2Wave":"pulse","osc2Semitones":0,"osc2DetuneCents":-6,"osc2Mix":0.55,"pulseWidth":0.42,"subMix":0.55,"filterKind":"lowpass","cutoffHz":420,"resonance":0.38,"filterEnvAmountHz":2400,"keyTrack":0.35,"filterEnvelope":{"attackSec":0.004,"decaySec":0.22,"sustainLevel":0.18,"releaseSec":0.14},"envelope":{"attackSec":0.004,"decaySec":0.18,"sustainLevel":0.76,"releaseSec":0.14}}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/va-super-lead",
        engine: "subtractive",
        category: "synth",
        label: "Detuned Super Lead (VA Subtractive)",
        patch_json: r#"{"version":1,"name":"Detuned Super Lead","engine":"subtractive","gain":0.8,"polyphony":12,"stereoSpread":0.35,"osc1Wave":"saw","osc2Wave":"saw","osc2Semitones":0,"osc2DetuneCents":16,"osc2Mix":0.9,"subMix":0.15,"filterKind":"lowpass","cutoffHz":2600,"resonance":0.3,"filterEnvAmountHz":3200,"keyTrack":0.65,"filterEnvelope":{"attackSec":0.008,"decaySec":0.28,"sustainLevel":0.48,"releaseSec":0.22},"lfoRateHz":5.4,"lfoPitchCents":9,"envelope":{"attackSec":0.008,"decaySec":0.16,"sustainLevel":0.84,"releaseSec":0.22}}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/va-synth-brass",
        engine: "subtractive",
        category: "synth",
        label: "80s Polysynth Brass (VA Subtractive)",
        patch_json: r#"{"version":1,"name":"80s Synth Brass","engine":"subtractive","gain":0.82,"polyphony":12,"stereoSpread":0.28,"osc1Wave":"saw","osc2Wave":"saw","osc2Semitones":0,"osc2DetuneCents":8.5,"osc2Mix":0.78,"filterKind":"lowpass","cutoffHz":750,"resonance":0.26,"filterEnvAmountHz":3600,"keyTrack":0.5,"filterEnvelope":{"attackSec":0.065,"decaySec":0.35,"sustainLevel":0.42,"releaseSec":0.26},"envelope":{"attackSec":0.035,"decaySec":0.25,"sustainLevel":0.8,"releaseSec":0.24}}"#,
    },
    // --- 4-op FM ---
    BuiltinSynthSpec {
        id: "midistage/fm-dx-epiano",
        engine: "fm",
        category: "fm",
        label: "DX Electric Piano (4-op FM)",
        patch_json: r#"{"version":1,"name":"DX Electric Piano","engine":"fm","gain":0.84,"polyphony":16,"stereoSpread":0.28,"algorithm":"dual_pair","feedback":0.18,"modulationIndex":2.4,"operators":[{"ratio":1,"detuneCents":0,"level":1,"velocitySens":0.55,"envelope":{"attackSec":0.004,"decaySec":1.35,"sustainLevel":0.22,"releaseSec":0.38}},{"ratio":1,"detuneCents":2,"level":0.65,"velocitySens":0.8,"envelope":{"attackSec":0.002,"decaySec":0.45,"sustainLevel":0.08,"releaseSec":0.22}},{"ratio":1,"detuneCents":-5,"level":0.62,"velocitySens":0.5,"envelope":{"attackSec":0.004,"decaySec":1.25,"sustainLevel":0.18,"releaseSec":0.36}},{"ratio":14,"detuneCents":0,"level":0.24,"velocitySens":0.95,"envelope":{"attackSec":0.001,"decaySec":0.075,"sustainLevel":0,"releaseSec":0.06}}]}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/fm-glass-bells",
        engine: "fm",
        category: "fm",
        label: "FM Glass Celesta Bells (4-op FM)",
        patch_json: r#"{"version":1,"name":"FM Glass Bells","engine":"fm","gain":0.8,"polyphony":16,"stereoSpread":0.4,"algorithm":"dual_pair","feedback":0.12,"modulationIndex":2.6,"operators":[{"ratio":1,"detuneCents":0,"level":1,"velocitySens":0.5,"envelope":{"attackSec":0.002,"decaySec":1.4,"sustainLevel":0.04,"releaseSec":0.75}},{"ratio":7,"detuneCents":2,"level":0.36,"velocitySens":0.85,"envelope":{"attackSec":0.001,"decaySec":0.18,"sustainLevel":0,"releaseSec":0.12}},{"ratio":2,"detuneCents":4,"level":0.55,"velocitySens":0.55,"envelope":{"attackSec":0.002,"decaySec":1.1,"sustainLevel":0,"releaseSec":0.65}},{"ratio":14,"detuneCents":-3,"level":0.28,"velocitySens":0.9,"envelope":{"attackSec":0.001,"decaySec":0.09,"sustainLevel":0,"releaseSec":0.08}}]}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/fm-wind-chimes",
        engine: "fm",
        category: "fm",
        label: "Crystal Wind Chimes (4-op FM)",
        patch_json: r#"{"version":1,"name":"Crystal Wind Chimes","engine":"fm","gain":0.78,"polyphony":20,"stereoSpread":0.65,"algorithm":"dual_pair","feedback":0.25,"modulationIndex":3.4,"operators":[{"ratio":1,"detuneCents":0,"level":0.95,"velocitySens":0.5,"envelope":{"attackSec":0.002,"decaySec":2.2,"sustainLevel":0,"releaseSec":1.4}},{"ratio":3.5,"detuneCents":6,"level":0.72,"velocitySens":0.8,"envelope":{"attackSec":0.001,"decaySec":0.85,"sustainLevel":0,"releaseSec":0.6}},{"ratio":2.756,"detuneCents":-4,"level":0.68,"velocitySens":0.6,"envelope":{"attackSec":0.002,"decaySec":1.9,"sustainLevel":0,"releaseSec":1.2}},{"ratio":5.404,"detuneCents":10,"level":0.58,"velocitySens":0.9,"envelope":{"attackSec":0.001,"decaySec":0.42,"sustainLevel":0,"releaseSec":0.35}}]}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/fm-punch-bass",
        engine: "fm",
        category: "fm",
        label: "Punchy FM Synth Bass (4-op FM)",
        patch_json: r#"{"version":1,"name":"Punchy FM Bass","engine":"fm","gain":0.92,"polyphony":8,"stereoSpread":0.05,"algorithm":"branch","feedback":0.42,"modulationIndex":3.1,"operators":[{"ratio":1,"detuneCents":0,"level":1,"velocitySens":0.45,"envelope":{"attackSec":0.003,"decaySec":0.32,"sustainLevel":0.58,"releaseSec":0.12}},{"ratio":1,"detuneCents":0,"level":0.72,"velocitySens":0.75,"envelope":{"attackSec":0.002,"decaySec":0.16,"sustainLevel":0.12,"releaseSec":0.08}},{"ratio":2,"detuneCents":0,"level":0.52,"velocitySens":0.85,"envelope":{"attackSec":0.002,"decaySec":0.11,"sustainLevel":0.05,"releaseSec":0.06}},{"ratio":3,"detuneCents":2,"level":0.38,"velocitySens":0.9,"envelope":{"attackSec":0.001,"decaySec":0.07,"sustainLevel":0,"releaseSec":0.05}}]}"#,
    },
    // --- Plucked Folk / Oriental Physical Modeling ---
    BuiltinSynthSpec {
        id: "midistage/pluck-pipa",
        engine: "pluck",
        category: "plucked",
        label: "Pipa Plucked Lute (Karplus-Strong Physical)",
        patch_json: r#"{"version":1,"name":"Pipa Physical Pluck","engine":"pluck","gain":0.92,"polyphony":16,"stereoSpread":0.18,"pickPosition":0.13,"damping":0.24,"decay":0.9925,"brightness":0.88,"excitationNoise":0.82,"excitationSaw":0.18,"bodyResonanceHz":340,"bodyResonanceMix":0.28,"releaseSec":0.18}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/pluck-guzheng",
        engine: "pluck",
        category: "plucked",
        label: "Guzheng Resonant Pluck (Karplus-Strong Physical)",
        patch_json: r#"{"version":1,"name":"Guzheng Physical Pluck","engine":"pluck","gain":0.88,"polyphony":16,"stereoSpread":0.3,"pickPosition":0.26,"damping":0.18,"decay":0.9965,"brightness":0.82,"excitationNoise":0.86,"excitationSaw":0.14,"bodyResonanceHz":235,"bodyResonanceMix":0.24,"releaseSec":0.55}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/pluck-harp",
        engine: "pluck",
        category: "plucked",
        label: "Warm Finger Harp (Karplus-Strong Physical)",
        patch_json: r#"{"version":1,"name":"Finger Harp Physical","engine":"pluck","gain":0.86,"polyphony":20,"stereoSpread":0.38,"pickPosition":0.42,"damping":0.32,"decay":0.996,"brightness":0.62,"excitationNoise":0.9,"excitationSaw":0.1,"bodyResonanceHz":195,"bodyResonanceMix":0.2,"releaseSec":0.65}"#,
    },
    // --- Chiptune / Retro 8-bit ---
    BuiltinSynthSpec {
        id: "midistage/chip-square-lead",
        engine: "chiptune",
        category: "chiptune",
        label: "NES Square Lead (Chiptune)",
        patch_json: r#"{"version":1,"name":"NES Square Lead","engine":"chiptune","gain":0.72,"polyphony":8,"stereoSpread":0.12,"waveform":"pulse","dutyCycle":0.25,"vibratoDepthCents":12,"vibratoRateHz":5.8,"envelope":{"attackSec":0.004,"decaySec":0.14,"sustainLevel":0.75,"releaseSec":0.12}}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/chip-pwm-arp",
        engine: "chiptune",
        category: "chiptune",
        label: "SID PWM Chord Arp (Chiptune)",
        patch_json: r#"{"version":1,"name":"SID PWM Arp","engine":"chiptune","gain":0.7,"polyphony":8,"stereoSpread":0.2,"waveform":"pulse","dutyCycle":0.35,"pwmDepth":0.65,"pwmRateHz":2.8,"arpeggioSemitones":[0,4,7],"arpeggioRateHz":16,"envelope":{"attackSec":0.004,"decaySec":0.16,"sustainLevel":0.72,"releaseSec":0.16}}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/chip-triangle-bass",
        engine: "chiptune",
        category: "chiptune",
        label: "NES Triangle Bass (Chiptune)",
        patch_json: r#"{"version":1,"name":"NES Triangle Bass","engine":"chiptune","gain":0.92,"polyphony":4,"stereoSpread":0,"waveform":"triangle","bitCrushSteps":16,"envelope":{"attackSec":0.003,"decaySec":0.08,"sustainLevel":0.88,"releaseSec":0.06}}"#,
    },
    BuiltinSynthSpec {
        id: "midistage/chip-retro-noise",
        engine: "chiptune",
        category: "chiptune",
        label: "Retro LFSR Noise Perc (Chiptune)",
        patch_json: r#"{"version":1,"name":"Retro LFSR Noise","engine":"chiptune","gain":0.78,"polyphony":8,"stereoSpread":0.15,"waveform":"noise","envelope":{"attackSec":0.002,"decaySec":0.18,"sustainLevel":0.05,"releaseSec":0.12}}"#,
    },
];

/// Returns all 24 zero-config 0 KB built-in algorithmic synth presets shipped with `midistage-core`.
pub fn builtin_synth_presets() -> &'static [BuiltinSynthSpec] {
    BUILTIN_SYNTHS
}

/// Checks whether `id` matches a built-in zero-config `midistage/*` algorithmic synth ID.
pub fn is_builtin_synth_id(id: &str) -> bool {
    let trimmed = id.trim();
    BUILTIN_SYNTHS.iter().any(|spec| spec.id == trimmed)
}

/// Looks up and parses a built-in zero-config `midistage/*` algorithmic synth patch on demand.
pub fn resolve_builtin_synth_patch(id: &str) -> Option<(SynthPatch, &'static str)> {
    let trimmed = id.trim();
    let spec = BUILTIN_SYNTHS.iter().find(|spec| spec.id == trimmed)?;
    let patch = SynthPatch::from_json_bytes(spec.patch_json.as_bytes()).ok()?;
    Some((patch, spec.patch_json))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::MidiStageEngine;
    use crate::model::{PlaybackScore, ScoreNote, ScoreTrack};

    #[test]
    fn all_24_builtin_synth_presets_parse_and_render_audibly_without_config() {
        let presets = builtin_synth_presets();
        assert_eq!(presets.len(), 24);

        let mut engine = MidiStageEngine::new(48_000).expect("create engine");
        let mut left = vec![0.0_f32; 1024];
        let mut right = vec![0.0_f32; 1024];

        for spec in presets {
            assert!(is_builtin_synth_id(spec.id));
            assert!(engine.has_soundfont(spec.id));
            let (patch, _) =
                resolve_builtin_synth_patch(spec.id).expect("builtin preset must parse");
            patch.validate().expect("builtin preset must validate");

            let is_drum = spec.engine == "drum_kit";
            let channel = if is_drum { 9 } else { 0 };
            let pitch = if is_drum { 36 } else { 60 };
            let summary = engine
                .load_score(&PlaybackScore {
                    ppqn: 480,
                    default_sound_font_id: None,
                    time_signatures: vec![],
                    tempo_events: vec![],
                    tracks: vec![ScoreTrack {
                        id: spec.id.to_owned(),
                        name: spec.label.to_owned(),
                        default_channel: channel,
                        default_bank: 0,
                        default_program: 0,
                        sound_font_id: Some(spec.id.to_owned()),
                        notes: vec![ScoreNote {
                            start_tick: 0,
                            duration_ticks: 480,
                            pitch,
                            velocity: 108,
                            channel: Some(channel),
                            note_id: None,
                            measure_id: None,
                        }],
                        controls: vec![],
                    }],
                })
                .expect("load score with builtin synth id");
            assert!(
                summary.missing_sound_fonts.is_empty(),
                "builtin id {} must not be reported missing",
                spec.id
            );

            engine.play();
            let mut peak = 0.0_f32;
            for _ in 0..4 {
                left.fill(0.0);
                right.fill(0.0);
                engine.render_stereo(&mut left, &mut right);
                for (&l, &r) in left.iter().zip(right.iter()) {
                    assert!(l.is_finite() && r.is_finite());
                    peak = peak.max(l.abs()).max(r.abs());
                }
            }
            assert!(
                peak > 0.01,
                "builtin synth {} produced silent audio (peak={peak})",
                spec.id
            );
            engine.stop();
        }
    }

    #[test]
    fn user_registration_overrides_builtin_and_unregister_restores_builtin() {
        let mut engine = MidiStageEngine::new(48_000).expect("create engine");
        let id = "midistage/piano-physical-grand";
        assert!(engine.has_soundfont(id));
        assert!(engine.list_soundfonts().is_empty());

        let override_json = br#"{"version":1,"name":"Custom Override","engine":"chiptune","waveform":"pulse"}"#;
        let info = engine
            .register_synth_json(id, override_json)
            .expect("override builtin id");
        assert_eq!(info.id, id);
        assert_eq!(engine.list_soundfonts().len(), 1);

        assert!(engine.unregister_soundfont(id));
        assert!(engine.list_soundfonts().is_empty());
        // Built-in remains available after user override is removed!
        assert!(engine.has_soundfont(id));
    }
}
