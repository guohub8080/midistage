pub mod error;
pub mod sf2;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub use error::SplitError;
pub use sf2::{ParsedSf2, PresetHeader};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestEntry {
    pub bank: u16,
    pub program: u8,
    pub name: String,
    pub file: String,
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitManifest {
    pub version: u32,
    pub entries: Vec<ManifestEntry>,
}

#[derive(Debug, Clone)]
pub struct SlicedPreset {
    pub bank: u16,
    pub program: u8,
    pub name: String,
    pub file_name: String,
    pub bytes: Vec<u8>,
}

/// Splits an in-memory `.sf2` soundbank into per-`(bank, program)` standalone `.sf2` slices.
/// When `filter` is `Some`, only presets whose `(bank, program)` appear in `filter` are emitted.
pub fn split_soundfont_bytes(
    sf2_bytes: &[u8],
    filter: Option<&BTreeSet<(u16, u8)>>,
) -> Result<(SplitManifest, Vec<SlicedPreset>), SplitError> {
    let parsed = ParsedSf2::parse(sf2_bytes)?;
    let mut entries = Vec::new();
    let mut slices = Vec::new();

    for idx in 0..parsed.preset_count() {
        let header = &parsed.phdr[idx];
        let bank = header.bank;
        let program = (header.preset & 0x7F) as u8;
        if let Some(allowed) = filter {
            if !allowed.contains(&(bank, program)) {
                continue;
            }
        }

        let name = header.display_name();
        let file_name = format!("bank{bank:03}-prog{program:03}.sf2");
        let bytes = parsed.slice_preset(idx)?;
        let byte_len = bytes.len();

        entries.push(ManifestEntry {
            bank,
            program,
            name: name.clone(),
            file: file_name.clone(),
            bytes: byte_len,
        });
        slices.push(SlicedPreset {
            bank,
            program,
            name,
            file_name,
            bytes,
        });
    }

    entries.sort_by_key(|e| (e.bank, e.program));
    Ok((SplitManifest { version: 1, entries }, slices))
}

/// Reads an `.sf2` file from disk, writes each sliced preset `.sf2` and `manifest.json` into `out_dir`.
pub fn split_soundfont_file(
    input_path: &Path,
    out_dir: &Path,
    filter: Option<&BTreeSet<(u16, u8)>>,
) -> Result<SplitManifest, SplitError> {
    let raw = fs::read(input_path)?;
    let (manifest, slices) = split_soundfont_bytes(&raw, filter)?;

    fs::create_dir_all(out_dir)?;
    for slice in &slices {
        let target_path = out_dir.join(&slice.file_name);
        fs::write(&target_path, &slice.bytes)?;
    }

    let manifest_path = out_dir.join("manifest.json");
    let manifest_json = serde_json::to_string_pretty(&manifest)?;
    fs::write(&manifest_path, format!("{manifest_json}\n"))?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use midistage_core::{MidiStageEngine, PlaybackScore, ScoreNote, ScoreTrack};

    use super::*;

    /// Synthesizes a valid 3-preset SoundFont 2.01 binary (Piano 0:0, Violin 0:40, Drums 128:0)
    /// to test round-trip slicing AND real loading into `midistage-core` (`rustysynth`).
    fn build_synthetic_multi_preset_sf2() -> Vec<u8> {
        let sr = 44_100_u32;
        let len = 4096_usize;
        let pad = 46_usize;

        let mut smpl = Vec::new();
        let mut starts = Vec::new();
        let mut ends = Vec::new();

        // Sample 0: sine wave (A4 = 440 Hz), Sample 1: triangle wave, Sample 2: percussive burst.
        for kind in 0..3 {
            let start = (smpl.len() / 2) as u32;
            for i in 0..len {
                let phase = (i as f32 * 440.0 / sr as f32) % 1.0;
                let sample_f = match kind {
                    0 => (phase * TAU).sin() * 0.7,
                    1 => ((phase * 4.0 - 2.0).abs() - 1.0) * 0.65,
                    _ => ((phase * TAU * 2.0).sin() * (-6.0 * (i as f32 / len as f32)).exp()) * 0.8,
                };
                let s_i16 = (sample_f * f32::from(i16::MAX)) as i16;
                smpl.extend_from_slice(&s_i16.to_le_bytes());
            }
            let end = (smpl.len() / 2) as u32;
            smpl.resize(smpl.len() + pad * 2, 0);
            starts.push(start);
            ends.push(end);
        }

        let mut info = Vec::new();
        write_test_chunk(&mut info, b"ifil", &[2, 0, 1, 0]);
        write_test_chunk(&mut info, b"isng", b"EMU8000\0");
        write_test_chunk(&mut info, b"INAM", b"TestBank\0\0");
        let info_list = wrap_test_list(b"INFO", &info);

        let mut sdta = Vec::new();
        write_test_chunk(&mut sdta, b"smpl", &smpl);
        let sdta_list = wrap_test_list(b"sdta", &sdta);

        let mut pdta = Vec::new();

        // 3 presets + EOP
        let mut phdr = Vec::new();
        for (idx, (name, bank, preset)) in [
            ("Piano", 0_u16, 0_u16),
            ("Violin", 0_u16, 40_u16),
            ("StandardKit", 128_u16, 0_u16),
            ("EOP", 0_u16, 0_u16),
        ]
        .iter()
        .enumerate()
        {
            phdr.extend_from_slice(&fixed_20(name));
            phdr.extend_from_slice(&preset.to_le_bytes());
            phdr.extend_from_slice(&bank.to_le_bytes());
            phdr.extend_from_slice(&(idx as u16).to_le_bytes());
            phdr.extend_from_slice(&0_u32.to_le_bytes());
            phdr.extend_from_slice(&0_u32.to_le_bytes());
            phdr.extend_from_slice(&0_u32.to_le_bytes());
        }
        write_test_chunk(&mut pdta, b"phdr", &phdr);

        // 3 pbags + terminal
        let mut pbag = Vec::new();
        for i in 0..4_u16 {
            pbag.extend_from_slice(&i.to_le_bytes());
            pbag.extend_from_slice(&0_u16.to_le_bytes());
        }
        write_test_chunk(&mut pdta, b"pbag", &pbag);
        write_test_chunk(&mut pdta, b"pmod", &[0_u8; 10]);

        // 3 pgens (oper 41 = instrument) + terminal
        let mut pgen = Vec::new();
        for inst_id in 0..3_u16 {
            pgen.extend_from_slice(&41_u16.to_le_bytes());
            pgen.extend_from_slice(&inst_id.to_le_bytes());
        }
        pgen.extend_from_slice(&[0_u8; 4]);
        write_test_chunk(&mut pdta, b"pgen", &pgen);

        // 3 insts + EOI
        let mut inst = Vec::new();
        for (idx, name) in ["InstPiano", "InstViolin", "InstDrums", "EOI"]
            .iter()
            .enumerate()
        {
            inst.extend_from_slice(&fixed_20(name));
            inst.extend_from_slice(&(idx as u16).to_le_bytes());
        }
        write_test_chunk(&mut pdta, b"inst", &inst);

        // 3 ibags (2 gens per bag: sampleModes=1 + sampleID) + terminal
        let mut ibag = Vec::new();
        for i in 0..4_u16 {
            ibag.extend_from_slice(&(i * 2).to_le_bytes());
            ibag.extend_from_slice(&0_u16.to_le_bytes());
        }
        write_test_chunk(&mut pdta, b"ibag", &ibag);
        write_test_chunk(&mut pdta, b"imod", &[0_u8; 10]);

        let mut igen = Vec::new();
        for sample_id in 0..3_u16 {
            // oper 54 = sampleModes (1 = loop continuously)
            igen.extend_from_slice(&54_u16.to_le_bytes());
            igen.extend_from_slice(&1_u16.to_le_bytes());
            // oper 53 = sampleID
            igen.extend_from_slice(&53_u16.to_le_bytes());
            igen.extend_from_slice(&sample_id.to_le_bytes());
        }
        igen.extend_from_slice(&[0_u8; 4]);
        write_test_chunk(&mut pdta, b"igen", &igen);

        // 3 shdr + EOS
        let mut shdr = Vec::new();
        for (idx, name) in ["SmpPiano", "SmpViolin", "SmpDrums"].iter().enumerate() {
            shdr.extend_from_slice(&fixed_20(name));
            shdr.extend_from_slice(&starts[idx].to_le_bytes());
            shdr.extend_from_slice(&ends[idx].to_le_bytes());
            shdr.extend_from_slice(&(starts[idx] + 64).to_le_bytes());
            shdr.extend_from_slice(&(ends[idx] - 64).to_le_bytes());
            shdr.extend_from_slice(&sr.to_le_bytes());
            shdr.push(69); // A4
            shdr.push(0);
            shdr.extend_from_slice(&0_u16.to_le_bytes());
            shdr.extend_from_slice(&1_u16.to_le_bytes()); // monoSample
        }
        shdr.extend_from_slice(&fixed_20("EOS"));
        shdr.extend_from_slice(&[0_u8; 26]);
        write_test_chunk(&mut pdta, b"shdr", &shdr);

        let pdta_list = wrap_test_list(b"pdta", &pdta);
        let body_len = 4 + info_list.len() + sdta_list.len() + pdta_list.len();
        let mut riff = Vec::with_capacity(8 + body_len);
        riff.extend_from_slice(b"RIFF");
        riff.extend_from_slice(&(body_len as u32).to_le_bytes());
        riff.extend_from_slice(b"sfbk");
        riff.extend_from_slice(&info_list);
        riff.extend_from_slice(&sdta_list);
        riff.extend_from_slice(&pdta_list);
        riff
    }

    fn fixed_20(text: &str) -> [u8; 20] {
        let mut buf = [0_u8; 20];
        let b = text.as_bytes();
        let n = b.len().min(19);
        buf[..n].copy_from_slice(&b[..n]);
        buf
    }

    fn write_test_chunk(dst: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]) {
        dst.extend_from_slice(id);
        dst.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        dst.extend_from_slice(payload);
        if payload.len() & 1 == 1 {
            dst.push(0);
        }
    }

    fn wrap_test_list(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + body.len());
        out.extend_from_slice(b"LIST");
        out.extend_from_slice(&((4 + body.len()) as u32).to_le_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn splits_multi_preset_sf2_and_mounts_each_slice_into_rustysynth_hot_slot() {
        let full_sf2 = build_synthetic_multi_preset_sf2();
        let (manifest, slices) = split_soundfont_bytes(&full_sf2, None).unwrap();

        assert_eq!(manifest.version, 1);
        assert_eq!(manifest.entries.len(), 3);
        assert_eq!(slices.len(), 3);

        // Each single-instrument slice must be strictly smaller than the full 3-instrument bank.
        for slice in &slices {
            assert!(
                slice.bytes.len() < full_sf2.len(),
                "slice {} ({}) should be smaller than full bank ({})",
                slice.file_name,
                slice.bytes.len(),
                full_sf2.len()
            );
        }

        // Load Piano (0:0) and Violin (0:40) slices into midistage-core via hot-swap slots and render real PCM!
        let mut engine = MidiStageEngine::new(48_000).unwrap();
        let score = PlaybackScore {
            ppqn: 480,
            time_signatures: vec![],
            tempo_events: vec![],
            tracks: vec![
                ScoreTrack {
                    id: "t0".to_owned(),
                    name: "Piano".to_owned(),
                    default_channel: 0,
                    default_bank: 0,
                    default_program: 0,
                    notes: vec![ScoreNote {
                        start_tick: 0,
                        duration_ticks: 480,
                        pitch: 69,
                        velocity: 100,
                        channel: None,
                        note_id: None,
                        measure_id: None,
                    }],
                    controls: vec![],
                },
                ScoreTrack {
                    id: "t1".to_owned(),
                    name: "Violin".to_owned(),
                    default_channel: 1,
                    default_bank: 0,
                    default_program: 40,
                    notes: vec![ScoreNote {
                        start_tick: 0,
                        duration_ticks: 480,
                        pitch: 72,
                        velocity: 100,
                        channel: None,
                        note_id: None,
                        measure_id: None,
                    }],
                    controls: vec![],
                },
            ],
        };
        engine.load_score(&score).unwrap();

        // Mount piano slot first, start playing, then hot-swap violin slot mid-playback!
        let piano_slice = slices.iter().find(|s| s.bank == 0 && s.program == 0).unwrap();
        let violin_slice = slices.iter().find(|s| s.bank == 0 && s.program == 40).unwrap();

        engine
            .load_soundfont_slot(0, 0, &piano_slice.bytes)
            .unwrap();
        engine.play();

        let mut left = vec![0.0_f32; 512];
        let mut right = vec![0.0_f32; 512];
        engine.render_stereo(&mut left, &mut right);

        // Hot-swap violin slice while piano is actively sounding.
        engine
            .load_soundfont_slot(0, 40, &violin_slice.bytes)
            .unwrap();
        engine.render_stereo(&mut left, &mut right);

        let peak = left
            .iter()
            .chain(right.iter())
            .fold(0.0_f32, |acc, &s| {
                assert!(s.is_finite());
                acc.max(s.abs())
            });
        assert!(peak > 0.01, "expected audible rustysynth PCM from sliced SF2, peak={peak}");
    }
}
