use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU8};

use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};

use crate::error::SplitError;

pub const SF3_VORBIS_FLAG: u16 = 0x0010;

const GEN_INSTRUMENT: u16 = 41;
const GEN_KEY_RANGE: u16 = 43;
const GEN_SAMPLE_ID: u16 = 53;

const PHDR_STRIDE: usize = 38;
const BAG_STRIDE: usize = 4;
const MOD_STRIDE: usize = 10;
const GEN_STRIDE: usize = 4;
const INST_STRIDE: usize = 22;
const SHDR_STRIDE: usize = 46;
const SAMPLE_PAD_FRAMES: usize = 46;
const MIN_VORBIS_COMPRESS_FRAMES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SliceCompressMode {
    /// Preserves source encoding (losslessly slices `.sf3` Vorbis chunks or uncompressed `.sf2` PCM).
    Preserve,
    /// Compresses uncompressed PCM samples (>= 128 frames) into Ogg Vorbis `.sf3` while
    /// preserving any already-compressed Vorbis samples losslessly.
    CompressSf3 { quality: f32 },
}

#[derive(Debug, Clone)]
pub struct SliceOutput {
    pub bytes: Vec<u8>,
    pub is_sf3: bool,
}

#[derive(Debug, Clone)]
pub struct PresetHeader {
    pub name: [u8; 20],
    pub preset: u16,
    pub bank: u16,
    pub preset_bag_ndx: u16,
    pub library: u32,
    pub genre: u32,
    pub morphology: u32,
}

impl PresetHeader {
    pub fn display_name(&self) -> String {
        c_name_to_string(&self.name)
    }
}

#[derive(Debug, Clone, Copy)]
struct BagRecord {
    gen_ndx: u16,
    mod_ndx: u16,
}

#[derive(Debug, Clone, Copy)]
struct GenRecord {
    oper: u16,
    amount: u16,
}

#[derive(Debug, Clone)]
struct InstRecord {
    name: [u8; 20],
    inst_bag_ndx: u16,
}

#[derive(Debug, Clone)]
struct SampleHeader {
    name: [u8; 20],
    start: u32,
    end: u32,
    start_loop: u32,
    end_loop: u32,
    sample_rate: u32,
    original_pitch: u8,
    pitch_correction: i8,
    sample_link: u16,
    sample_type: u16,
}

#[derive(Debug, Clone)]
pub struct ParsedSf2 {
    pub phdr: Vec<PresetHeader>,
    major_version: u16,
    pbag: Vec<BagRecord>,
    pmod: Vec<[u8; MOD_STRIDE]>,
    pgen: Vec<GenRecord>,
    inst: Vec<InstRecord>,
    ibag: Vec<BagRecord>,
    imod: Vec<[u8; MOD_STRIDE]>,
    igen: Vec<GenRecord>,
    shdr: Vec<SampleHeader>,
    smpl: Vec<u8>,
    sm24: Option<Vec<u8>>,
}

impl ParsedSf2 {
    pub fn parse(bytes: &[u8]) -> Result<Self, SplitError> {
        if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"sfbk" {
            return Err(SplitError::InvalidRiff(
                "expected RIFF/sfbk header".to_owned(),
            ));
        }

        let riff_size = read_u32_le(bytes, 4)? as usize;
        let riff_end = (8_usize.saturating_add(riff_size)).min(bytes.len());

        let mut major_version: u16 = 2;
        let mut smpl: Option<Vec<u8>> = None;
        let mut sm24: Option<Vec<u8>> = None;
        let mut pdta_chunks: BTreeMap<[u8; 4], &[u8]> = BTreeMap::new();

        let mut cursor = 12_usize;
        while cursor + 8 <= riff_end {
            let id = read_fourcc(bytes, cursor)?;
            let chunk_size = read_u32_le(bytes, cursor + 4)? as usize;
            let payload_start = cursor + 8;
            let payload_end = payload_start
                .checked_add(chunk_size)
                .ok_or_else(|| SplitError::InvalidRiff("chunk size overflow".to_owned()))?;
            if payload_end > bytes.len() {
                return Err(SplitError::InvalidRiff(format!(
                    "chunk {:?} exceeds file bounds",
                    String::from_utf8_lossy(&id)
                )));
            }
            let payload = &bytes[payload_start..payload_end];

            if &id == b"LIST" && payload.len() >= 4 {
                let list_type = read_fourcc(payload, 0)?;
                match &list_type {
                    b"INFO" => {
                        for (sub_id, sub_payload) in iter_subchunks(&payload[4..])? {
                            if &sub_id == b"ifil" && sub_payload.len() >= 4 {
                                major_version = read_u16_le(sub_payload, 0)?;
                            }
                        }
                    }
                    b"sdta" => {
                        for (sub_id, sub_payload) in iter_subchunks(&payload[4..])? {
                            if &sub_id == b"smpl" {
                                smpl = Some(sub_payload.to_vec());
                            } else if &sub_id == b"sm24" {
                                sm24 = Some(sub_payload.to_vec());
                            }
                        }
                    }
                    b"pdta" => {
                        for (sub_id, sub_payload) in iter_subchunks(&payload[4..])? {
                            pdta_chunks.insert(sub_id, sub_payload);
                        }
                    }
                    _ => {}
                }
            }

            // RIFF chunks are word-aligned (even byte boundary).
            cursor = payload_end + (chunk_size & 1);
        }

        let smpl_data = smpl.ok_or(SplitError::MissingChunk("sdta/smpl"))?;
        let phdr = parse_phdr(require_chunk(&pdta_chunks, b"phdr", "pdta/phdr")?)?;
        let pbag = parse_bags(require_chunk(&pdta_chunks, b"pbag", "pdta/pbag")?, "pbag")?;
        let pmod = parse_mods(require_chunk(&pdta_chunks, b"pmod", "pdta/pmod")?, "pmod")?;
        let pgen = parse_gens(require_chunk(&pdta_chunks, b"pgen", "pdta/pgen")?, "pgen")?;
        let inst = parse_inst(require_chunk(&pdta_chunks, b"inst", "pdta/inst")?)?;
        let ibag = parse_bags(require_chunk(&pdta_chunks, b"ibag", "pdta/ibag")?, "ibag")?;
        let imod = parse_mods(require_chunk(&pdta_chunks, b"imod", "pdta/imod")?, "imod")?;
        let igen = parse_gens(require_chunk(&pdta_chunks, b"igen", "pdta/igen")?, "igen")?;
        let shdr = parse_shdr(require_chunk(&pdta_chunks, b"shdr", "pdta/shdr")?)?;

        if phdr.len() < 2 {
            return Err(SplitError::CorruptTable {
                table: "phdr",
                detail: "expected at least 1 preset plus EOP sentinel".to_owned(),
            });
        }

        Ok(Self {
            phdr,
            major_version,
            pbag,
            pmod,
            pgen,
            inst,
            ibag,
            imod,
            igen,
            shdr,
            smpl: smpl_data,
            sm24,
        })
    }

    pub fn preset_count(&self) -> usize {
        self.phdr.len().saturating_sub(1)
    }

    pub fn is_sf3(&self) -> bool {
        self.major_version >= 3
            || self
                .shdr
                .iter()
                .take(self.shdr.len().saturating_sub(1))
                .any(|s| (s.sample_type & SF3_VORBIS_FLAG) != 0)
    }

    /// Extracts a single preset (by index in `0..preset_count()`) preserving source SF2/SF3 format.
    pub fn slice_preset(&self, preset_index: usize) -> Result<Vec<u8>, SplitError> {
        Ok(self
            .slice_preset_with_options(preset_index, SliceCompressMode::Preserve, None)?
            .bytes)
    }

    /// Extracts a single preset with optional SF3 compression and optional MIDI key-range filter.
    /// Returns `Ok(None)` if `key_range` excludes all sounding zones in the preset.
    pub fn slice_preset_with_options(
        &self,
        preset_index: usize,
        compress: SliceCompressMode,
        key_range: Option<(u8, u8)>,
    ) -> Result<SliceOutput, SplitError> {
        let live_presets = self.preset_count();
        if preset_index >= live_presets {
            return Err(SplitError::CorruptTable {
                table: "phdr",
                detail: format!("preset index {preset_index} out of bounds ({live_presets})"),
            });
        }

        let phdr_cur = &self.phdr[preset_index];
        let phdr_next = &self.phdr[preset_index + 1];
        let pbag_start = usize::from(phdr_cur.preset_bag_ndx);
        let pbag_end = usize::from(phdr_next.preset_bag_ndx);
        if pbag_end < pbag_start || pbag_end >= self.pbag.len() {
            return Err(SplitError::CorruptTable {
                table: "pbag",
                detail: format!("invalid pbag range {pbag_start}..{pbag_end}"),
            });
        }

        // 1. Filter preset zones (keeping global zone + zones overlapping optional key_range).
        let mut kept_pbags: Vec<usize> = Vec::new();
        let mut used_inst_indices = BTreeSet::new();
        for bag_idx in pbag_start..pbag_end {
            let gen_start = usize::from(self.pbag[bag_idx].gen_ndx);
            let gen_end = usize::from(self.pbag[bag_idx + 1].gen_ndx);
            if gen_end < gen_start || gen_end > self.pgen.len() {
                return Err(SplitError::CorruptTable {
                    table: "pgen",
                    detail: format!("invalid pgen range {gen_start}..{gen_end}"),
                });
            }
            let gens = &self.pgen[gen_start..gen_end];
            let inst_gen = gens.iter().find(|g| g.oper == GEN_INSTRUMENT);
            let is_global = bag_idx == pbag_start && inst_gen.is_none();

            if !is_global && !zone_overlaps_key_range(gens, key_range) {
                continue;
            }
            kept_pbags.push(bag_idx);

            if let Some(g) = inst_gen {
                let inst_idx = usize::from(g.amount);
                if inst_idx + 1 >= self.inst.len() {
                    return Err(SplitError::CorruptTable {
                        table: "inst",
                        detail: format!("instrument index {inst_idx} out of bounds"),
                    });
                }
                used_inst_indices.insert(inst_idx);
            }
        }

        // 2. Filter instrument zones & collect referenced samples (plus stereo-linked partner samples).
        let mut kept_ibags_by_inst: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut used_sample_indices = BTreeSet::new();
        let live_samples = self.shdr.len().saturating_sub(1);

        for &old_inst_idx in &used_inst_indices {
            let ibag_start = usize::from(self.inst[old_inst_idx].inst_bag_ndx);
            let ibag_end = usize::from(self.inst[old_inst_idx + 1].inst_bag_ndx);
            if ibag_end < ibag_start || ibag_end >= self.ibag.len() {
                return Err(SplitError::CorruptTable {
                    table: "ibag",
                    detail: format!("invalid ibag range {ibag_start}..{ibag_end}"),
                });
            }
            let mut inst_kept = Vec::new();
            for bag_idx in ibag_start..ibag_end {
                let gen_start = usize::from(self.ibag[bag_idx].gen_ndx);
                let gen_end = usize::from(self.ibag[bag_idx + 1].gen_ndx);
                if gen_end < gen_start || gen_end > self.igen.len() {
                    return Err(SplitError::CorruptTable {
                        table: "igen",
                        detail: format!("invalid igen range {gen_start}..{gen_end}"),
                    });
                }
                let gens = &self.igen[gen_start..gen_end];
                let sample_gen = gens.iter().find(|g| g.oper == GEN_SAMPLE_ID);
                let is_global = bag_idx == ibag_start && sample_gen.is_none();

                if !is_global && !zone_overlaps_key_range(gens, key_range) {
                    continue;
                }
                inst_kept.push(bag_idx);

                if let Some(g) = sample_gen {
                    let s_idx = usize::from(g.amount);
                    if s_idx >= live_samples {
                        return Err(SplitError::CorruptTable {
                            table: "shdr",
                            detail: format!("sample index {s_idx} out of bounds"),
                        });
                    }
                    used_sample_indices.insert(s_idx);
                    // Preserve stereo-linked partner sample (masking ROM 0x8000 and SF3 Vorbis 0x0010).
                    let base_type = self.shdr[s_idx].sample_type & !(0x8000 | SF3_VORBIS_FLAG);
                    if matches!(base_type, 2 | 4 | 8) {
                        let link = usize::from(self.shdr[s_idx].sample_link);
                        if link < live_samples {
                            used_sample_indices.insert(link);
                        }
                    }
                }
            }
            kept_ibags_by_inst.insert(old_inst_idx, inst_kept);
        }

        let inst_remap: BTreeMap<usize, u16> = used_inst_indices
            .iter()
            .enumerate()
            .map(|(new_idx, &old_idx)| (old_idx, new_idx as u16))
            .collect();

        let sample_remap: BTreeMap<usize, u16> = used_sample_indices
            .iter()
            .enumerate()
            .map(|(new_idx, &old_idx)| (old_idx, new_idx as u16))
            .collect();

        // 3. Prepare each kept sample (either uncompressed PCM or Vorbis-compressed SF3).
        enum PreparedSample {
            Pcm {
                pcm_bytes: Vec<u8>,
                pcm24_bytes: Option<Vec<u8>>,
                rel_loop_start: u32,
                rel_loop_end: u32,
            },
            Vorbis {
                ogg_bytes: Vec<u8>,
                rel_loop_start: u32,
                rel_loop_end: u32,
            },
        }

        let total_src_samples = self.smpl.len() / 2;
        let has_valid_sm24 = !self.is_sf3()
            && matches!(compress, SliceCompressMode::Preserve)
            && self
                .sm24
                .as_ref()
                .is_some_and(|s24| s24.len() >= total_src_samples);

        let mut prepared: Vec<(usize, PreparedSample)> =
            Vec::with_capacity(used_sample_indices.len());
        let mut output_has_vorbis = false;

        for &old_s_idx in &used_sample_indices {
            let old = &self.shdr[old_s_idx];
            let is_src_vorbis = (old.sample_type & SF3_VORBIS_FLAG) != 0;

            if is_src_vorbis {
                let byte_start = old.start as usize;
                let byte_end = (old.end as usize).min(self.smpl.len());
                if byte_end < byte_start {
                    return Err(SplitError::CorruptTable {
                        table: "shdr",
                        detail: format!("SF3 sample {old_s_idx} has end < start"),
                    });
                }
                output_has_vorbis = true;
                prepared.push((
                    old_s_idx,
                    PreparedSample::Vorbis {
                        ogg_bytes: self.smpl[byte_start..byte_end].to_vec(),
                        rel_loop_start: old.start_loop,
                        rel_loop_end: old.end_loop,
                    },
                ));
                continue;
            }

            // Source sample is uncompressed 16-bit PCM.
            let (byte_start, byte_end, is_sample_indexed) =
                if (old.end as usize) >= (old.start as usize)
                    && (old.end as usize).saturating_mul(2) <= self.smpl.len()
                {
                    ((old.start as usize) * 2, (old.end as usize) * 2, true)
                } else if (old.end as usize) >= (old.start as usize)
                    && (old.end as usize) <= self.smpl.len()
                {
                    let len = ((old.end as usize) - (old.start as usize)) & !1;
                    (old.start as usize, (old.start as usize) + len, false)
                } else {
                    return Err(SplitError::CorruptTable {
                        table: "shdr",
                        detail: format!(
                            "sample {old_s_idx} range {}..{} out of bounds",
                            old.start, old.end
                        ),
                    });
                };

            let pcm_slice = &self.smpl[byte_start..byte_end];
            let sample_len = (pcm_slice.len() / 2) as u32;
            let rel_loop_start = if is_sample_indexed {
                old.start_loop.saturating_sub(old.start).min(sample_len)
            } else {
                old.start_loop.min(sample_len)
            };
            let rel_loop_end = if is_sample_indexed {
                old.end_loop
                    .saturating_sub(old.start)
                    .min(sample_len)
                    .max(rel_loop_start)
            } else {
                old.end_loop.min(sample_len).max(rel_loop_start)
            };

            match compress {
                SliceCompressMode::CompressSf3 { quality }
                    if (sample_len as usize) >= MIN_VORBIS_COMPRESS_FRAMES =>
                {
                    let ogg_bytes = encode_pcm_i16_to_vorbis(
                        pcm_slice,
                        old.sample_rate,
                        quality,
                        (old_s_idx as i32).wrapping_add(1),
                    )?;
                    output_has_vorbis = true;
                    prepared.push((
                        old_s_idx,
                        PreparedSample::Vorbis {
                            ogg_bytes,
                            rel_loop_start,
                            rel_loop_end,
                        },
                    ));
                }
                _ => {
                    let pcm24 = if has_valid_sm24 {
                        self.sm24.as_ref().map(|s24| {
                            let s = old.start as usize;
                            let e = (s + sample_len as usize).min(s24.len());
                            s24[s..e].to_vec()
                        })
                    } else {
                        None
                    };
                    prepared.push((
                        old_s_idx,
                        PreparedSample::Pcm {
                            pcm_bytes: pcm_slice.to_vec(),
                            pcm24_bytes: pcm24,
                            rel_loop_start,
                            rel_loop_end,
                        },
                    ));
                }
            }
        }

        // Write ALL uncompressed PCM samples first (even byte offset 0..N) so sample-point indices
        // stay 100% valid even in mixed SF3 files, then append all Vorbis byte blocks.
        let mut new_smpl: Vec<u8> = Vec::new();
        let mut new_sm24: Option<Vec<u8>> = if has_valid_sm24 && !output_has_vorbis {
            Some(Vec::new())
        } else {
            None
        };
        let mut built_shdr: Vec<Option<SampleHeader>> = vec![None; prepared.len()];

        for (slot_idx, (old_s_idx, item)) in prepared.iter().enumerate() {
            if let PreparedSample::Pcm {
                pcm_bytes,
                pcm24_bytes,
                rel_loop_start,
                rel_loop_end,
            } = item
            {
                let old = &self.shdr[*old_s_idx];
                let sample_len = (pcm_bytes.len() / 2) as u32;
                let new_start = (new_smpl.len() / 2) as u32;
                let new_end = new_start
                    .checked_add(sample_len)
                    .ok_or(SplitError::IndexOverflow("smpl sample count"))?;
                new_smpl.extend_from_slice(pcm_bytes);
                new_smpl.resize(new_smpl.len() + SAMPLE_PAD_FRAMES * 2, 0);

                if let (Some(dst24), Some(src24)) = (new_sm24.as_mut(), pcm24_bytes.as_ref()) {
                    dst24.extend_from_slice(src24);
                    dst24.resize(dst24.len() + SAMPLE_PAD_FRAMES, 0);
                }

                let remapped_link = sample_remap
                    .get(&usize::from(old.sample_link))
                    .copied()
                    .unwrap_or(0);
                built_shdr[slot_idx] = Some(SampleHeader {
                    name: old.name,
                    start: new_start,
                    end: new_end,
                    start_loop: new_start + *rel_loop_start,
                    end_loop: new_start + *rel_loop_end,
                    sample_rate: old.sample_rate,
                    original_pitch: old.original_pitch,
                    pitch_correction: old.pitch_correction,
                    sample_link: remapped_link,
                    sample_type: old.sample_type & !SF3_VORBIS_FLAG,
                });
            }
        }

        for (slot_idx, (old_s_idx, item)) in prepared.iter().enumerate() {
            if let PreparedSample::Vorbis {
                ogg_bytes,
                rel_loop_start,
                rel_loop_end,
            } = item
            {
                let old = &self.shdr[*old_s_idx];
                let new_start = u32::try_from(new_smpl.len())
                    .map_err(|_| SplitError::IndexOverflow("sf3 smpl byte offset"))?;
                new_smpl.extend_from_slice(ogg_bytes);
                let new_end = u32::try_from(new_smpl.len())
                    .map_err(|_| SplitError::IndexOverflow("sf3 smpl byte offset"))?;

                let remapped_link = sample_remap
                    .get(&usize::from(old.sample_link))
                    .copied()
                    .unwrap_or(0);
                built_shdr[slot_idx] = Some(SampleHeader {
                    name: old.name,
                    start: new_start,
                    end: new_end,
                    start_loop: *rel_loop_start,
                    end_loop: *rel_loop_end,
                    sample_rate: old.sample_rate,
                    original_pitch: old.original_pitch,
                    pitch_correction: old.pitch_correction,
                    sample_link: remapped_link,
                    sample_type: old.sample_type | SF3_VORBIS_FLAG,
                });
            }
        }

        let mut new_shdr: Vec<SampleHeader> = Vec::with_capacity(prepared.len() + 1);
        for rec in built_shdr.into_iter().flatten() {
            new_shdr.push(rec);
        }
        new_shdr.push(sentinel_shdr());

        // 4. Build remapped inst / ibag / imod / igen tables.
        let mut new_inst: Vec<InstRecord> = Vec::with_capacity(used_inst_indices.len() + 1);
        let mut new_ibag: Vec<BagRecord> = Vec::new();
        let mut new_imod: Vec<[u8; MOD_STRIDE]> = Vec::new();
        let mut new_igen: Vec<GenRecord> = Vec::new();

        for &old_inst_idx in &used_inst_indices {
            let old_inst = &self.inst[old_inst_idx];
            let kept = kept_ibags_by_inst
                .get(&old_inst_idx)
                .map(Vec::as_slice)
                .unwrap_or(&[]);

            new_inst.push(InstRecord {
                name: old_inst.name,
                inst_bag_ndx: to_u16(new_ibag.len(), "ibag")?,
            });

            for &bag_idx in kept {
                let gen_start = usize::from(self.ibag[bag_idx].gen_ndx);
                let gen_end = usize::from(self.ibag[bag_idx + 1].gen_ndx);
                let mod_start = usize::from(self.ibag[bag_idx].mod_ndx);
                let mod_end = usize::from(self.ibag[bag_idx + 1].mod_ndx);

                new_ibag.push(BagRecord {
                    gen_ndx: to_u16(new_igen.len(), "igen")?,
                    mod_ndx: to_u16(new_imod.len(), "imod")?,
                });

                for g in &self.igen[gen_start..gen_end] {
                    if g.oper == GEN_SAMPLE_ID {
                        let mapped = sample_remap
                            .get(&usize::from(g.amount))
                            .copied()
                            .ok_or(SplitError::IndexOverflow("sample remap"))?;
                        new_igen.push(GenRecord {
                            oper: GEN_SAMPLE_ID,
                            amount: mapped,
                        });
                    } else {
                        new_igen.push(*g);
                    }
                }
                if mod_end >= mod_start && mod_end <= self.imod.len() {
                    new_imod.extend_from_slice(&self.imod[mod_start..mod_end]);
                }
            }
        }
        new_inst.push(InstRecord {
            name: fixed_name("EOI"),
            inst_bag_ndx: to_u16(new_ibag.len(), "ibag sentinel")?,
        });
        new_ibag.push(BagRecord {
            gen_ndx: to_u16(new_igen.len(), "igen sentinel")?,
            mod_ndx: to_u16(new_imod.len(), "imod sentinel")?,
        });
        new_imod.push([0_u8; MOD_STRIDE]);
        new_igen.push(GenRecord { oper: 0, amount: 0 });

        // 5. Build remapped phdr / pbag / pmod / pgen tables for this single preset.
        let mut new_pbag: Vec<BagRecord> = Vec::new();
        let mut new_pmod: Vec<[u8; MOD_STRIDE]> = Vec::new();
        let mut new_pgen: Vec<GenRecord> = Vec::new();

        for &bag_idx in &kept_pbags {
            let gen_start = usize::from(self.pbag[bag_idx].gen_ndx);
            let gen_end = usize::from(self.pbag[bag_idx + 1].gen_ndx);
            let mod_start = usize::from(self.pbag[bag_idx].mod_ndx);
            let mod_end = usize::from(self.pbag[bag_idx + 1].mod_ndx);

            new_pbag.push(BagRecord {
                gen_ndx: to_u16(new_pgen.len(), "pgen")?,
                mod_ndx: to_u16(new_pmod.len(), "pmod")?,
            });

            for g in &self.pgen[gen_start..gen_end] {
                if g.oper == GEN_INSTRUMENT {
                    let mapped = inst_remap
                        .get(&usize::from(g.amount))
                        .copied()
                        .ok_or(SplitError::IndexOverflow("instrument remap"))?;
                    new_pgen.push(GenRecord {
                        oper: GEN_INSTRUMENT,
                        amount: mapped,
                    });
                } else {
                    new_pgen.push(*g);
                }
            }
            if mod_end >= mod_start && mod_end <= self.pmod.len() {
                new_pmod.extend_from_slice(&self.pmod[mod_start..mod_end]);
            }
        }
        let new_phdr = vec![
            PresetHeader {
                name: phdr_cur.name,
                preset: phdr_cur.preset,
                bank: phdr_cur.bank,
                preset_bag_ndx: 0,
                library: phdr_cur.library,
                genre: phdr_cur.genre,
                morphology: phdr_cur.morphology,
            },
            PresetHeader {
                name: fixed_name("EOP"),
                preset: 0,
                bank: 0,
                preset_bag_ndx: to_u16(new_pbag.len(), "pbag sentinel")?,
                library: 0,
                genre: 0,
                morphology: 0,
            },
        ];
        new_pbag.push(BagRecord {
            gen_ndx: to_u16(new_pgen.len(), "pgen sentinel")?,
            mod_ndx: to_u16(new_pmod.len(), "pmod sentinel")?,
        });
        new_pmod.push([0_u8; MOD_STRIDE]);
        new_pgen.push(GenRecord { oper: 0, amount: 0 });

        // 6. Assemble INFO + sdta + pdta into final RIFF/sfbk binary.
        let output_is_sf3 = output_has_vorbis;
        let slice_title = phdr_cur.display_name();
        let info_list = build_info_list(
            if slice_title.is_empty() {
                "midistage-slice"
            } else {
                &slice_title
            },
            output_is_sf3,
            new_sm24.is_some(),
        );
        let sdta_list = build_sdta_list(&new_smpl, new_sm24.as_deref());
        let pdta_list = build_pdta_list(
            &new_phdr, &new_pbag, &new_pmod, &new_pgen, &new_inst, &new_ibag, &new_imod, &new_igen,
            &new_shdr,
        );

        let body_len = 4 + info_list.len() + sdta_list.len() + pdta_list.len();
        let mut out = Vec::with_capacity(8 + body_len);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(body_len as u32).to_le_bytes());
        out.extend_from_slice(b"sfbk");
        out.extend_from_slice(&info_list);
        out.extend_from_slice(&sdta_list);
        out.extend_from_slice(&pdta_list);
        Ok(SliceOutput {
            bytes: out,
            is_sf3: output_is_sf3,
        })
    }
}

fn zone_overlaps_key_range(gens: &[GenRecord], filter: Option<(u8, u8)>) -> bool {
    let Some((filter_lo, filter_hi)) = filter else {
        return true;
    };
    let Some(range_gen) = gens.iter().find(|g| g.oper == GEN_KEY_RANGE) else {
        return true;
    };
    let zone_lo = (range_gen.amount & 0x00FF) as u8;
    let zone_hi = ((range_gen.amount >> 8) & 0x00FF) as u8;
    zone_lo <= filter_hi && zone_hi >= filter_lo
}

fn encode_pcm_i16_to_vorbis(
    pcm_le_bytes: &[u8],
    sample_rate: u32,
    quality: f32,
    stream_serial: i32,
) -> Result<Vec<u8>, SplitError> {
    let clamped_sr = sample_rate.clamp(8_000, 192_000);
    let sr = NonZeroU32::new(clamped_sr)
        .ok_or_else(|| SplitError::VorbisEncode("invalid sample rate".to_owned()))?;
    let channels = NonZeroU8::new(1)
        .ok_or_else(|| SplitError::VorbisEncode("invalid channel count".to_owned()))?;
    let clamped_quality = if quality.is_finite() {
        quality.clamp(-0.2, 1.0)
    } else {
        0.45
    };

    let mut samples_f32 = Vec::with_capacity(pcm_le_bytes.len() / 2);
    for chunk in pcm_le_bytes.chunks_exact(2) {
        let s = i16::from_le_bytes([chunk[0], chunk[1]]);
        samples_f32.push(f32::from(s) / 32768.0);
    }

    let mut ogg_buf = Vec::new();
    let mut encoder = VorbisEncoderBuilder::new_with_serial(sr, channels, &mut ogg_buf, stream_serial)
        .bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr {
            target_quality: clamped_quality,
        })
        .build()
        .map_err(|err| SplitError::VorbisEncode(err.to_string()))?;

    // Feed in 4096-frame blocks for steady encoder framing.
    for block in samples_f32.chunks(4096) {
        encoder
            .encode_audio_block([block])
            .map_err(|err| SplitError::VorbisEncode(err.to_string()))?;
    }
    encoder
        .finish()
        .map_err(|err| SplitError::VorbisEncode(err.to_string()))?;

    Ok(ogg_buf)
}

fn require_chunk<'a>(
    chunks: &BTreeMap<[u8; 4], &'a [u8]>,
    id: &[u8; 4],
    label: &'static str,
) -> Result<&'a [u8], SplitError> {
    chunks
        .get(id)
        .copied()
        .ok_or(SplitError::MissingChunk(label))
}

type Subchunk<'a> = ([u8; 4], &'a [u8]);

fn iter_subchunks(data: &[u8]) -> Result<Vec<Subchunk<'_>>, SplitError> {
    let mut out = Vec::new();
    let mut pos = 0_usize;
    while pos + 8 <= data.len() {
        let id = read_fourcc(data, pos)?;
        let len = read_u32_le(data, pos + 4)? as usize;
        let start = pos + 8;
        let end = start
            .checked_add(len)
            .ok_or_else(|| SplitError::InvalidRiff("subchunk overflow".to_owned()))?;
        if end > data.len() {
            return Err(SplitError::InvalidRiff(format!(
                "subchunk {:?} truncated",
                String::from_utf8_lossy(&id)
            )));
        }
        out.push((id, &data[start..end]));
        pos = end + (len & 1);
    }
    Ok(out)
}

fn parse_phdr(data: &[u8]) -> Result<Vec<PresetHeader>, SplitError> {
    if data.len() % PHDR_STRIDE != 0 {
        return Err(SplitError::CorruptTable {
            table: "phdr",
            detail: format!("byte length {} not divisible by {PHDR_STRIDE}", data.len()),
        });
    }
    let mut out = Vec::with_capacity(data.len() / PHDR_STRIDE);
    for chunk in data.chunks_exact(PHDR_STRIDE) {
        let mut name = [0_u8; 20];
        name.copy_from_slice(&chunk[0..20]);
        out.push(PresetHeader {
            name,
            preset: read_u16_le(chunk, 20)?,
            bank: read_u16_le(chunk, 22)?,
            preset_bag_ndx: read_u16_le(chunk, 24)?,
            library: read_u32_le(chunk, 26)?,
            genre: read_u32_le(chunk, 30)?,
            morphology: read_u32_le(chunk, 34)?,
        });
    }
    Ok(out)
}

fn parse_bags(data: &[u8], table: &'static str) -> Result<Vec<BagRecord>, SplitError> {
    if data.len() % BAG_STRIDE != 0 {
        return Err(SplitError::CorruptTable {
            table,
            detail: format!("byte length {} not divisible by {BAG_STRIDE}", data.len()),
        });
    }
    let mut out = Vec::with_capacity(data.len() / BAG_STRIDE);
    for chunk in data.chunks_exact(BAG_STRIDE) {
        out.push(BagRecord {
            gen_ndx: read_u16_le(chunk, 0)?,
            mod_ndx: read_u16_le(chunk, 2)?,
        });
    }
    Ok(out)
}

fn parse_mods(data: &[u8], table: &'static str) -> Result<Vec<[u8; MOD_STRIDE]>, SplitError> {
    if data.len() % MOD_STRIDE != 0 {
        return Err(SplitError::CorruptTable {
            table,
            detail: format!("byte length {} not divisible by {MOD_STRIDE}", data.len()),
        });
    }
    let mut out = Vec::with_capacity(data.len() / MOD_STRIDE);
    for chunk in data.chunks_exact(MOD_STRIDE) {
        let mut rec = [0_u8; MOD_STRIDE];
        rec.copy_from_slice(chunk);
        out.push(rec);
    }
    Ok(out)
}

fn parse_gens(data: &[u8], table: &'static str) -> Result<Vec<GenRecord>, SplitError> {
    if data.len() % GEN_STRIDE != 0 {
        return Err(SplitError::CorruptTable {
            table,
            detail: format!("byte length {} not divisible by {GEN_STRIDE}", data.len()),
        });
    }
    let mut out = Vec::with_capacity(data.len() / GEN_STRIDE);
    for chunk in data.chunks_exact(GEN_STRIDE) {
        out.push(GenRecord {
            oper: read_u16_le(chunk, 0)?,
            amount: read_u16_le(chunk, 2)?,
        });
    }
    Ok(out)
}

fn parse_inst(data: &[u8]) -> Result<Vec<InstRecord>, SplitError> {
    if data.len() % INST_STRIDE != 0 {
        return Err(SplitError::CorruptTable {
            table: "inst",
            detail: format!("byte length {} not divisible by {INST_STRIDE}", data.len()),
        });
    }
    let mut out = Vec::with_capacity(data.len() / INST_STRIDE);
    for chunk in data.chunks_exact(INST_STRIDE) {
        let mut name = [0_u8; 20];
        name.copy_from_slice(&chunk[0..20]);
        out.push(InstRecord {
            name,
            inst_bag_ndx: read_u16_le(chunk, 20)?,
        });
    }
    Ok(out)
}

fn parse_shdr(data: &[u8]) -> Result<Vec<SampleHeader>, SplitError> {
    if data.len() % SHDR_STRIDE != 0 {
        return Err(SplitError::CorruptTable {
            table: "shdr",
            detail: format!("byte length {} not divisible by {SHDR_STRIDE}", data.len()),
        });
    }
    let mut out = Vec::with_capacity(data.len() / SHDR_STRIDE);
    for chunk in data.chunks_exact(SHDR_STRIDE) {
        let mut name = [0_u8; 20];
        name.copy_from_slice(&chunk[0..20]);
        out.push(SampleHeader {
            name,
            start: read_u32_le(chunk, 20)?,
            end: read_u32_le(chunk, 24)?,
            start_loop: read_u32_le(chunk, 28)?,
            end_loop: read_u32_le(chunk, 32)?,
            sample_rate: read_u32_le(chunk, 36)?,
            original_pitch: chunk[40],
            pitch_correction: chunk[41] as i8,
            sample_link: read_u16_le(chunk, 42)?,
            sample_type: read_u16_le(chunk, 44)?,
        });
    }
    Ok(out)
}

fn build_info_list(title: &str, is_sf3: bool, has_sm24: bool) -> Vec<u8> {
    let mut body = Vec::new();
    let (major, minor): (u16, u16) = if is_sf3 {
        (3, 0)
    } else if has_sm24 {
        (2, 4)
    } else {
        (2, 1)
    };
    let mut ifil = [0_u8; 4];
    ifil[0..2].copy_from_slice(&major.to_le_bytes());
    ifil[2..4].copy_from_slice(&minor.to_le_bytes());
    write_chunk(&mut body, b"ifil", &ifil);
    write_chunk(&mut body, b"isng", &zstr_even("EMU8000"));
    write_chunk(&mut body, b"INAM", &zstr_even(title));
    write_chunk(&mut body, b"ISFT", &zstr_even("midistage-sf2-split"));
    wrap_list(b"INFO", &body)
}

fn build_sdta_list(smpl: &[u8], sm24: Option<&[u8]>) -> Vec<u8> {
    let mut body = Vec::with_capacity(smpl.len() + 32);
    write_chunk(&mut body, b"smpl", smpl);
    if let Some(s24) = sm24 {
        write_chunk(&mut body, b"sm24", s24);
    }
    wrap_list(b"sdta", &body)
}

#[allow(clippy::too_many_arguments)]
fn build_pdta_list(
    phdr: &[PresetHeader],
    pbag: &[BagRecord],
    pmod: &[[u8; MOD_STRIDE]],
    pgen: &[GenRecord],
    inst: &[InstRecord],
    ibag: &[BagRecord],
    imod: &[[u8; MOD_STRIDE]],
    igen: &[GenRecord],
    shdr: &[SampleHeader],
) -> Vec<u8> {
    let mut body = Vec::new();

    let mut phdr_bytes = Vec::with_capacity(phdr.len() * PHDR_STRIDE);
    for p in phdr {
        phdr_bytes.extend_from_slice(&p.name);
        phdr_bytes.extend_from_slice(&p.preset.to_le_bytes());
        phdr_bytes.extend_from_slice(&p.bank.to_le_bytes());
        phdr_bytes.extend_from_slice(&p.preset_bag_ndx.to_le_bytes());
        phdr_bytes.extend_from_slice(&p.library.to_le_bytes());
        phdr_bytes.extend_from_slice(&p.genre.to_le_bytes());
        phdr_bytes.extend_from_slice(&p.morphology.to_le_bytes());
    }
    write_chunk(&mut body, b"phdr", &phdr_bytes);
    write_chunk(&mut body, b"pbag", &encode_bags(pbag));
    write_chunk(&mut body, b"pmod", &encode_mods(pmod));
    write_chunk(&mut body, b"pgen", &encode_gens(pgen));

    let mut inst_bytes = Vec::with_capacity(inst.len() * INST_STRIDE);
    for i in inst {
        inst_bytes.extend_from_slice(&i.name);
        inst_bytes.extend_from_slice(&i.inst_bag_ndx.to_le_bytes());
    }
    write_chunk(&mut body, b"inst", &inst_bytes);
    write_chunk(&mut body, b"ibag", &encode_bags(ibag));
    write_chunk(&mut body, b"imod", &encode_mods(imod));
    write_chunk(&mut body, b"igen", &encode_gens(igen));

    let mut shdr_bytes = Vec::with_capacity(shdr.len() * SHDR_STRIDE);
    for s in shdr {
        shdr_bytes.extend_from_slice(&s.name);
        shdr_bytes.extend_from_slice(&s.start.to_le_bytes());
        shdr_bytes.extend_from_slice(&s.end.to_le_bytes());
        shdr_bytes.extend_from_slice(&s.start_loop.to_le_bytes());
        shdr_bytes.extend_from_slice(&s.end_loop.to_le_bytes());
        shdr_bytes.extend_from_slice(&s.sample_rate.to_le_bytes());
        shdr_bytes.push(s.original_pitch);
        shdr_bytes.push(s.pitch_correction as u8);
        shdr_bytes.extend_from_slice(&s.sample_link.to_le_bytes());
        shdr_bytes.extend_from_slice(&s.sample_type.to_le_bytes());
    }
    write_chunk(&mut body, b"shdr", &shdr_bytes);

    wrap_list(b"pdta", &body)
}

fn encode_bags(bags: &[BagRecord]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bags.len() * BAG_STRIDE);
    for b in bags {
        out.extend_from_slice(&b.gen_ndx.to_le_bytes());
        out.extend_from_slice(&b.mod_ndx.to_le_bytes());
    }
    out
}

fn encode_mods(mods: &[[u8; MOD_STRIDE]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(mods.len() * MOD_STRIDE);
    for m in mods {
        out.extend_from_slice(m);
    }
    out
}

fn encode_gens(gens: &[GenRecord]) -> Vec<u8> {
    let mut out = Vec::with_capacity(gens.len() * GEN_STRIDE);
    for g in gens {
        out.extend_from_slice(&g.oper.to_le_bytes());
        out.extend_from_slice(&g.amount.to_le_bytes());
    }
    out
}

fn write_chunk(dst: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]) {
    dst.extend_from_slice(id);
    dst.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    dst.extend_from_slice(payload);
    if payload.len() & 1 == 1 {
        dst.push(0);
    }
}

fn wrap_list(list_type: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + body.len());
    out.extend_from_slice(b"LIST");
    out.extend_from_slice(&((4 + body.len()) as u32).to_le_bytes());
    out.extend_from_slice(list_type);
    out.extend_from_slice(body);
    out
}

fn zstr_even(text: &str) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0);
    if bytes.len() & 1 == 1 {
        bytes.push(0);
    }
    bytes
}

fn fixed_name(text: &str) -> [u8; 20] {
    let mut out = [0_u8; 20];
    let src = text.as_bytes();
    let len = src.len().min(19);
    out[..len].copy_from_slice(&src[..len]);
    out
}

fn c_name_to_string(raw: &[u8; 20]) -> String {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).trim().to_owned()
}

fn sentinel_shdr() -> SampleHeader {
    SampleHeader {
        name: fixed_name("EOS"),
        start: 0,
        end: 0,
        start_loop: 0,
        end_loop: 0,
        sample_rate: 0,
        original_pitch: 0,
        pitch_correction: 0,
        sample_link: 0,
        sample_type: 0,
    }
}

fn to_u16(val: usize, field: &'static str) -> Result<u16, SplitError> {
    u16::try_from(val).map_err(|_| SplitError::IndexOverflow(field))
}

fn read_fourcc(data: &[u8], offset: usize) -> Result<[u8; 4], SplitError> {
    let slice = data
        .get(offset..offset + 4)
        .ok_or_else(|| SplitError::InvalidRiff("unexpected EOF reading fourcc".to_owned()))?;
    Ok([slice[0], slice[1], slice[2], slice[3]])
}

fn read_u16_le(data: &[u8], offset: usize) -> Result<u16, SplitError> {
    let slice = data
        .get(offset..offset + 2)
        .ok_or_else(|| SplitError::InvalidRiff("unexpected EOF reading u16".to_owned()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(data: &[u8], offset: usize) -> Result<u32, SplitError> {
    let slice = data
        .get(offset..offset + 4)
        .ok_or_else(|| SplitError::InvalidRiff("unexpected EOF reading u32".to_owned()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
