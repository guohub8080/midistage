use std::collections::{BTreeMap, BTreeSet};

use crate::error::SplitError;

const GEN_INSTRUMENT: u16 = 41;
const GEN_SAMPLE_ID: u16 = 53;

const PHDR_STRIDE: usize = 38;
const BAG_STRIDE: usize = 4;
const MOD_STRIDE: usize = 10;
const GEN_STRIDE: usize = 4;
const INST_STRIDE: usize = 22;
const SHDR_STRIDE: usize = 46;
const SAMPLE_PAD_FRAMES: usize = 46;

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

    /// Extracts a single preset (by index in `0..preset_count()`) into a self-contained SF2.01 binary.
    pub fn slice_preset(&self, preset_index: usize) -> Result<Vec<u8>, SplitError> {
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

        // 1. Collect referenced instruments in deterministic order.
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
            for g in &self.pgen[gen_start..gen_end] {
                if g.oper == GEN_INSTRUMENT {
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
        }

        let inst_remap: BTreeMap<usize, u16> = used_inst_indices
            .iter()
            .enumerate()
            .map(|(new_idx, &old_idx)| (old_idx, new_idx as u16))
            .collect();

        // 2. Collect referenced samples (plus stereo-linked partner samples).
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
            for bag_idx in ibag_start..ibag_end {
                let gen_start = usize::from(self.ibag[bag_idx].gen_ndx);
                let gen_end = usize::from(self.ibag[bag_idx + 1].gen_ndx);
                if gen_end < gen_start || gen_end > self.igen.len() {
                    return Err(SplitError::CorruptTable {
                        table: "igen",
                        detail: format!("invalid igen range {gen_start}..{gen_end}"),
                    });
                }
                for g in &self.igen[gen_start..gen_end] {
                    if g.oper == GEN_SAMPLE_ID {
                        let s_idx = usize::from(g.amount);
                        if s_idx >= live_samples {
                            return Err(SplitError::CorruptTable {
                                table: "shdr",
                                detail: format!("sample index {s_idx} out of bounds"),
                            });
                        }
                        used_sample_indices.insert(s_idx);
                        // Preserve stereo-linked partner sample if valid.
                        let s_type = self.shdr[s_idx].sample_type & 0x7FFF;
                        if matches!(s_type, 2 | 4 | 8) {
                            let link = usize::from(self.shdr[s_idx].sample_link);
                            if link < live_samples {
                                used_sample_indices.insert(link);
                            }
                        }
                    }
                }
            }
        }

        let sample_remap: BTreeMap<usize, u16> = used_sample_indices
            .iter()
            .enumerate()
            .map(|(new_idx, &old_idx)| (old_idx, new_idx as u16))
            .collect();

        // 3. Build compact smpl / optional sm24 & rebased shdr table.
        let total_src_samples = self.smpl.len() / 2;
        let has_valid_sm24 = self
            .sm24
            .as_ref()
            .is_some_and(|s24| s24.len() >= total_src_samples);

        let mut new_smpl: Vec<u8> = Vec::new();
        let mut new_sm24: Option<Vec<u8>> = if has_valid_sm24 {
            Some(Vec::new())
        } else {
            None
        };
        let mut new_shdr: Vec<SampleHeader> = Vec::with_capacity(used_sample_indices.len() + 1);

        for &old_s_idx in &used_sample_indices {
            let old = &self.shdr[old_s_idx];
            let old_start = old.start as usize;
            let old_end = (old.end as usize).min(total_src_samples);
            if old_end < old_start {
                return Err(SplitError::CorruptTable {
                    table: "shdr",
                    detail: format!("sample {old_s_idx} has end < start"),
                });
            }
            let sample_len = old_end - old_start;
            let new_start = (new_smpl.len() / 2) as u32;
            let new_end = new_start
                .checked_add(sample_len as u32)
                .ok_or(SplitError::IndexOverflow("smpl sample count"))?;

            let byte_start = old_start * 2;
            let byte_end = old_end * 2;
            new_smpl.extend_from_slice(&self.smpl[byte_start..byte_end]);
            // SF2.01 requires 46 zero-valued sample frames padding after every sample.
            new_smpl.resize(new_smpl.len() + SAMPLE_PAD_FRAMES * 2, 0);

            if let (Some(dst24), Some(src24)) = (new_sm24.as_mut(), self.sm24.as_ref()) {
                dst24.extend_from_slice(&src24[old_start..old_end]);
                dst24.resize(dst24.len() + SAMPLE_PAD_FRAMES, 0);
            }

            let rel_loop_start = old.start_loop.saturating_sub(old.start).min(sample_len as u32);
            let rel_loop_end = old.end_loop.saturating_sub(old.start).min(sample_len as u32);
            let remapped_link = sample_remap
                .get(&usize::from(old.sample_link))
                .copied()
                .unwrap_or(0);

            new_shdr.push(SampleHeader {
                name: old.name,
                start: new_start,
                end: new_end,
                start_loop: new_start + rel_loop_start,
                end_loop: new_start + rel_loop_end,
                sample_rate: old.sample_rate,
                original_pitch: old.original_pitch,
                pitch_correction: old.pitch_correction,
                sample_link: remapped_link,
                sample_type: old.sample_type,
            });
        }
        new_shdr.push(sentinel_shdr());

        // 4. Build remapped inst / ibag / imod / igen tables.
        let mut new_inst: Vec<InstRecord> = Vec::with_capacity(used_inst_indices.len() + 1);
        let mut new_ibag: Vec<BagRecord> = Vec::new();
        let mut new_imod: Vec<[u8; MOD_STRIDE]> = Vec::new();
        let mut new_igen: Vec<GenRecord> = Vec::new();

        for &old_inst_idx in &used_inst_indices {
            let old_inst = &self.inst[old_inst_idx];
            let ibag_start = usize::from(old_inst.inst_bag_ndx);
            let ibag_end = usize::from(self.inst[old_inst_idx + 1].inst_bag_ndx);

            new_inst.push(InstRecord {
                name: old_inst.name,
                inst_bag_ndx: to_u16(new_ibag.len(), "ibag")?,
            });

            for bag_idx in ibag_start..ibag_end {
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

        for bag_idx in pbag_start..pbag_end {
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
        let slice_title = phdr_cur.display_name();
        let info_list = build_info_list(
            if slice_title.is_empty() {
                "midistage-slice"
            } else {
                &slice_title
            },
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
        Ok(out)
    }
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

fn build_info_list(title: &str, has_sm24: bool) -> Vec<u8> {
    let mut body = Vec::new();
    let minor: u16 = if has_sm24 { 4 } else { 1 };
    let mut ifil = [0_u8; 4];
    ifil[0..2].copy_from_slice(&2_u16.to_le_bytes());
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
    let mut out = [0_u8; 4];
    out.copy_from_slice(slice);
    Ok(out)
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
