use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use rustysynth::SoundFont;
use serde::{Deserialize, Serialize};

use crate::algosynth::SynthPatch;
use crate::builtin_synths::{is_builtin_synth_id, resolve_builtin_synth_patch};
use crate::error::MidistageError;
use crate::sampler::SampleZone;
use crate::sf3::load_soundfont_any;

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9 + 63) & !63);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0_u32; 64];
    for block in padded.chunks_exact(64) {
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisteredSoundFontInfo {
    pub id: String,
    pub kind: String,
    pub sha256: String,
    pub approx_bytes: usize,
    pub preset_count: usize,
    pub is_reused_from_cache: bool,
}

#[derive(Clone)]
pub enum RegisteredInstrument {
    SoundFont {
        sound_font: Arc<SoundFont>,
        sha256: String,
        approx_bytes: usize,
        preset_count: usize,
    },
    Sampler {
        zones: Arc<Vec<SampleZone>>,
        sha256: String,
        approx_bytes: usize,
    },
    Synth {
        patch: Arc<SynthPatch>,
        sha256: String,
        approx_bytes: usize,
    },
}

#[derive(Default)]
struct RegistryInner {
    by_id: BTreeMap<String, RegisteredInstrument>,
    builtin_cache: BTreeMap<String, RegisteredInstrument>,
    sf2_by_hash: BTreeMap<String, Arc<SoundFont>>,
}

/// Shareable, deduplicating registry of named SoundFonts (`Arc<SoundFont>`) and Sampler instruments.
///
/// Cloning `SharedSoundFontRegistry` shares the exact same underlying parsed PCM memory across
/// multiple tracks, scores, and `MidiStageEngine` instances (both native Rust and WASM).
#[derive(Clone, Default)]
pub struct SharedSoundFontRegistry {
    inner: Arc<RwLock<RegistryInner>>,
}

impl SharedSoundFontRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an `.sf2` SoundFont under `id`.
    /// - If `id` already holds the same content hash, reuses it immediately with zero re-parsing.
    /// - If another `id` already registered identical `.sf2` bytes, shares the same `Arc<SoundFont>` memory.
    pub fn register_sf2(
        &self,
        id: &str,
        sf2_bytes: &[u8],
    ) -> Result<RegisteredSoundFontInfo, MidistageError> {
        let trimmed_id = id.trim();
        if trimmed_id.is_empty() {
            return Err(MidistageError::InvalidSoundFont(
                "SoundFont id must not be empty".to_owned(),
            ));
        }
        if sf2_bytes.is_empty() {
            return Err(MidistageError::EmptyInput);
        }

        let hash = sha256_hex(sf2_bytes);
        let approx_bytes = sf2_bytes.len();

        // Fast path: check if identical hash is already parsed in shared memory.
        if let Ok(guard) = self.inner.read() {
            if let Some(RegisteredInstrument::SoundFont {
                sha256,
                approx_bytes: existing_bytes,
                preset_count,
                ..
            }) = guard.by_id.get(trimmed_id)
            {
                if sha256 == &hash {
                    return Ok(RegisteredSoundFontInfo {
                        id: trimmed_id.to_owned(),
                        kind: "sf2".to_owned(),
                        sha256: hash,
                        approx_bytes: *existing_bytes,
                        preset_count: *preset_count,
                        is_reused_from_cache: true,
                    });
                }
            }
        }

        let existing_arc = self
            .inner
            .read()
            .ok()
            .and_then(|guard| guard.sf2_by_hash.get(&hash).cloned());

        let (sound_font, is_reused) = match existing_arc {
            Some(arc) => (arc, true),
            None => {
                let parsed = load_soundfont_any(sf2_bytes)?;
                (Arc::new(parsed), false)
            }
        };

        let preset_count = sound_font.get_presets().len();
        if let Ok(mut guard) = self.inner.write() {
            guard
                .sf2_by_hash
                .entry(hash.clone())
                .or_insert_with(|| Arc::clone(&sound_font));
            guard.by_id.insert(
                trimmed_id.to_owned(),
                RegisteredInstrument::SoundFont {
                    sound_font,
                    sha256: hash.clone(),
                    approx_bytes,
                    preset_count,
                },
            );
        }

        Ok(RegisteredSoundFontInfo {
            id: trimmed_id.to_owned(),
            kind: "sf2".to_owned(),
            sha256: hash,
            approx_bytes,
            preset_count,
            is_reused_from_cache: is_reused,
        })
    }

    /// Registers (or appends to) a named multi-zone Sampler instrument under `id`.
    pub fn register_sampler_zone(
        &self,
        id: &str,
        zone: SampleZone,
        should_replace: bool,
    ) -> Result<RegisteredSoundFontInfo, MidistageError> {
        let trimmed_id = id.trim();
        if trimmed_id.is_empty() {
            return Err(MidistageError::InvalidSample(
                "Sampler id must not be empty".to_owned(),
            ));
        }

        let mut new_zones = if !should_replace {
            self.inner
                .read()
                .ok()
                .and_then(|guard| match guard.by_id.get(trimmed_id) {
                    Some(RegisteredInstrument::Sampler { zones, .. }) => Some((**zones).clone()),
                    _ => None,
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        new_zones.push(zone);

        let mut approx_bytes = 0_usize;
        for z in &new_zones {
            approx_bytes = approx_bytes.saturating_add(z.samples_l.len().saturating_mul(2));
            if let Some(ref r) = z.samples_r {
                approx_bytes = approx_bytes.saturating_add(r.len().saturating_mul(2));
            }
        }
        let zone_count = new_zones.len();
        let hash = sha256_hex(format!("sampler:{trimmed_id}:{zone_count}:{approx_bytes}").as_bytes());
        let zones_arc = Arc::new(new_zones);

        if let Ok(mut guard) = self.inner.write() {
            guard.by_id.insert(
                trimmed_id.to_owned(),
                RegisteredInstrument::Sampler {
                    zones: zones_arc,
                    sha256: hash.clone(),
                    approx_bytes,
                },
            );
        }

        Ok(RegisteredSoundFontInfo {
            id: trimmed_id.to_owned(),
            kind: "sampler".to_owned(),
            sha256: hash,
            approx_bytes,
            preset_count: zone_count,
            is_reused_from_cache: false,
        })
    }

    /// Registers a named declarative algorithmic `SynthPatch` under `id`.
    pub fn register_synth(
        &self,
        id: &str,
        patch: SynthPatch,
    ) -> Result<RegisteredSoundFontInfo, MidistageError> {
        let trimmed_id = id.trim();
        if trimmed_id.is_empty() {
            return Err(MidistageError::InvalidSynthPatch(
                "Synth id must not be empty".to_owned(),
            ));
        }
        patch.validate()?;
        let canonical = serde_json::to_vec(&patch)
            .map_err(|err| MidistageError::InvalidSynthPatch(err.to_string()))?;
        let approx_bytes = canonical.len();
        let hash = sha256_hex(&canonical);

        if let Ok(guard) = self.inner.read() {
            if let Some(RegisteredInstrument::Synth {
                sha256,
                approx_bytes: existing_bytes,
                ..
            }) = guard.by_id.get(trimmed_id)
            {
                if sha256 == &hash {
                    return Ok(RegisteredSoundFontInfo {
                        id: trimmed_id.to_owned(),
                        kind: "synth".to_owned(),
                        sha256: hash,
                        approx_bytes: *existing_bytes,
                        preset_count: 1,
                        is_reused_from_cache: true,
                    });
                }
            }
        }

        if let Ok(mut guard) = self.inner.write() {
            guard.by_id.insert(
                trimmed_id.to_owned(),
                RegisteredInstrument::Synth {
                    patch: Arc::new(patch),
                    sha256: hash.clone(),
                    approx_bytes,
                },
            );
        }

        Ok(RegisteredSoundFontInfo {
            id: trimmed_id.to_owned(),
            kind: "synth".to_owned(),
            sha256: hash,
            approx_bytes,
            preset_count: 1,
            is_reused_from_cache: false,
        })
    }

    /// Parses and registers a declarative algorithmic synth patch from UTF-8 JSON bytes.
    pub fn register_synth_json(
        &self,
        id: &str,
        json_bytes: &[u8],
    ) -> Result<RegisteredSoundFontInfo, MidistageError> {
        let patch = SynthPatch::from_json_bytes(json_bytes)?;
        self.register_synth(id, patch)
    }

    pub fn get(&self, id: &str) -> Option<RegisteredInstrument> {
        let trimmed = id.trim();
        if let Ok(guard) = self.inner.read() {
            if let Some(found) = guard.by_id.get(trimmed) {
                return Some(found.clone());
            }
            if let Some(cached) = guard.builtin_cache.get(trimmed) {
                return Some(cached.clone());
            }
        }
        let (patch, raw_json) = resolve_builtin_synth_patch(trimmed)?;
        let entry = RegisteredInstrument::Synth {
            patch: Arc::new(patch),
            sha256: sha256_hex(raw_json.as_bytes()),
            approx_bytes: raw_json.len(),
        };
        if let Ok(mut guard) = self.inner.write() {
            guard
                .builtin_cache
                .entry(trimmed.to_owned())
                .or_insert_with(|| entry.clone());
        }
        Some(entry)
    }

    pub fn contains(&self, id: &str) -> bool {
        let trimmed = id.trim();
        let has_user = self
            .inner
            .read()
            .ok()
            .is_some_and(|guard| guard.by_id.contains_key(trimmed));
        has_user || is_builtin_synth_id(trimmed)
    }

    pub fn unregister(&self, id: &str) -> bool {
        let trimmed = id.trim();
        let Ok(mut guard) = self.inner.write() else {
            return false;
        };
        let removed = guard.by_id.remove(trimmed);
        if let Some(RegisteredInstrument::SoundFont { sha256, .. }) = removed {
            let still_referenced = guard.by_id.values().any(|entry| {
                matches!(entry, RegisteredInstrument::SoundFont { sha256: h, .. } if h == &sha256)
            });
            if !still_referenced {
                guard.sf2_by_hash.remove(&sha256);
            }
            return true;
        }
        removed.is_some()
    }

    pub fn list(&self) -> Vec<RegisteredSoundFontInfo> {
        let Ok(guard) = self.inner.read() else {
            return Vec::new();
        };
        guard
            .by_id
            .iter()
            .map(|(id, entry)| match entry {
                RegisteredInstrument::SoundFont {
                    sha256,
                    approx_bytes,
                    preset_count,
                    ..
                } => RegisteredSoundFontInfo {
                    id: id.clone(),
                    kind: "sf2".to_owned(),
                    sha256: sha256.clone(),
                    approx_bytes: *approx_bytes,
                    preset_count: *preset_count,
                    is_reused_from_cache: false,
                },
                RegisteredInstrument::Sampler {
                    zones,
                    sha256,
                    approx_bytes,
                } => RegisteredSoundFontInfo {
                    id: id.clone(),
                    kind: "sampler".to_owned(),
                    sha256: sha256.clone(),
                    approx_bytes: *approx_bytes,
                    preset_count: zones.len(),
                    is_reused_from_cache: false,
                },
                RegisteredInstrument::Synth {
                    sha256,
                    approx_bytes,
                    ..
                } => RegisteredSoundFontInfo {
                    id: id.clone(),
                    kind: "synth".to_owned(),
                    sha256: sha256.clone(),
                    approx_bytes: *approx_bytes,
                    preset_count: 1,
                    is_reused_from_cache: false,
                },
            })
            .collect()
    }

    /// Returns number of unique parsed `Arc<SoundFont>` blocks held in shared memory.
    pub fn unique_sf2_count(&self) -> usize {
        self.inner
            .read()
            .ok()
            .map_or(0, |guard| guard.sf2_by_hash.len())
    }
}

/// Parses an optional SoundFont tag from MIDI Meta text / TrackName / InstrumentName.
/// Supported forms: `@sf:<id>` or `[sf:<id>]` or `sf=<id>` (e.g. `Piano @sf:steinway-grand`).
pub fn parse_soundfont_tag(text: &str) -> Option<String> {
    for prefix in ["@sf:", "[sf:", "sf="] {
        if let Some(pos) = text.find(prefix) {
            let rest = &text[pos + prefix.len()..];
            let id: String = rest
                .chars()
                .take_while(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':')
                })
                .collect();
            let trimmed = id.trim_matches(':');
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_midi_meta_soundfont_tags() {
        assert_eq!(
            parse_soundfont_tag("Grand Piano @sf:steinway-grand"),
            Some("steinway-grand".to_owned())
        );
        assert_eq!(
            parse_soundfont_tag("Guzheng [sf:book/guzheng.v1] solo"),
            Some("book/guzheng.v1".to_owned())
        );
        assert_eq!(
            parse_soundfont_tag("sf=gm-basic"),
            Some("gm-basic".to_owned())
        );
        assert_eq!(parse_soundfont_tag("Acoustic Grand Piano"), None);
    }
}
