use std::io::Cursor;

use lewton::inside_ogg::OggStreamReader;
use rustysynth::SoundFont;

use crate::error::MidistageError;

/// SF3 sample-header flag bit indicating an Ogg Vorbis compressed sample in `sdta/smpl`.
pub const SF3_VORBIS_FLAG: u16 = 0x0010;

const SHDR_STRIDE: usize = 46;
const SF2_PAD_FRAMES: usize = 46;

/// Returns `true` if `bytes` is a SoundFont 3 (`.sf3`) binary (`ifil` major >= 3 or any `shdr`
/// sample carries the `0x0010` Ogg Vorbis flag).
pub fn is_sf3_bytes(bytes: &[u8]) -> bool {
    inspect_sf_chunks(bytes)
        .map(|chunks| chunks.is_sf3)
        .unwrap_or(false)
}

/// Loads either standard SoundFont 2 (`.sf2`) or Ogg Vorbis compressed SoundFont 3 (`.sf3`)
/// transparently in pure Rust (works identically on native targets and `wasm32-unknown-unknown`).
pub fn load_soundfont_any(bytes: &[u8]) -> Result<SoundFont, MidistageError> {
    if bytes.is_empty() {
        return Err(MidistageError::InvalidSoundFont(
            "empty SoundFont buffer".to_owned(),
        ));
    }

    let chunks = inspect_sf_chunks(bytes)?;
    if !chunks.is_sf3 {
        let mut cursor = Cursor::new(bytes);
        return SoundFont::new(&mut cursor)
            .map_err(|err| MidistageError::InvalidSoundFont(err.to_string()));
    }

    let sf2_bytes = transcode_sf3_to_sf2(&chunks)?;
    let mut cursor = Cursor::new(sf2_bytes.as_slice());
    SoundFont::new(&mut cursor).map_err(|err| MidistageError::InvalidSoundFont(err.to_string()))
}

/// Transcodes a SoundFont 3 (`.sf3`) binary into an in-memory SoundFont 2.01 (`.sf2`) binary
/// by decoding every Ogg Vorbis sample block into 16-bit PCM and rebasing sample & loop offsets.
pub fn sf3_to_sf2_bytes(bytes: &[u8]) -> Result<Vec<u8>, MidistageError> {
    let chunks = inspect_sf_chunks(bytes)?;
    if !chunks.is_sf3 {
        return Ok(bytes.to_vec());
    }
    transcode_sf3_to_sf2(&chunks)
}

struct ParsedSfChunks<'a> {
    info_subchunks: Vec<([u8; 4], &'a [u8])>,
    smpl: &'a [u8],
    pdta_subchunks: Vec<([u8; 4], &'a [u8])>,
    is_sf3: bool,
}

fn inspect_sf_chunks(bytes: &[u8]) -> Result<ParsedSfChunks<'_>, MidistageError> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"sfbk" {
        return Err(MidistageError::InvalidSoundFont(
            "expected RIFF/sfbk SoundFont header".to_owned(),
        ));
    }

    let riff_size = read_u32_le(bytes, 4)? as usize;
    let riff_end = 8_usize.saturating_add(riff_size).min(bytes.len());

    let mut info_subchunks: Vec<([u8; 4], &[u8])> = Vec::new();
    let mut smpl: Option<&[u8]> = None;
    let mut pdta_subchunks: Vec<([u8; 4], &[u8])> = Vec::new();
    let mut major_version: u16 = 2;
    let mut has_vorbis_sample = false;

    let mut cursor = 12_usize;
    while cursor + 8 <= riff_end {
        let id = read_fourcc(bytes, cursor)?;
        let chunk_size = read_u32_le(bytes, cursor + 4)? as usize;
        let payload_start = cursor + 8;
        let payload_end = payload_start
            .checked_add(chunk_size)
            .ok_or_else(|| MidistageError::InvalidSoundFont("RIFF chunk overflow".to_owned()))?;
        if payload_end > bytes.len() {
            return Err(MidistageError::InvalidSoundFont(
                "truncated RIFF chunk in SoundFont".to_owned(),
            ));
        }
        let payload = &bytes[payload_start..payload_end];

        if &id == b"LIST" && payload.len() >= 4 {
            let list_type = read_fourcc(payload, 0)?;
            match &list_type {
                b"INFO" => {
                    for (sub_id, sub_data) in iter_subchunks(&payload[4..])? {
                        if &sub_id == b"ifil" && sub_data.len() >= 4 {
                            major_version = read_u16_le(sub_data, 0)?;
                        }
                        info_subchunks.push((sub_id, sub_data));
                    }
                }
                b"sdta" => {
                    for (sub_id, sub_data) in iter_subchunks(&payload[4..])? {
                        if &sub_id == b"smpl" {
                            smpl = Some(sub_data);
                        }
                    }
                }
                b"pdta" => {
                    for (sub_id, sub_data) in iter_subchunks(&payload[4..])? {
                        if &sub_id == b"shdr" && sub_data.len() >= SHDR_STRIDE {
                            let count = sub_data.len() / SHDR_STRIDE;
                            let live = count.saturating_sub(1);
                            for idx in 0..live {
                                let off = idx * SHDR_STRIDE;
                                let s_type = read_u16_le(sub_data, off + 44)?;
                                if (s_type & SF3_VORBIS_FLAG) != 0 {
                                    has_vorbis_sample = true;
                                    break;
                                }
                            }
                        }
                        pdta_subchunks.push((sub_id, sub_data));
                    }
                }
                _ => {}
            }
        }

        cursor = payload_end + (chunk_size & 1);
    }

    let smpl_data = smpl.ok_or_else(|| {
        MidistageError::InvalidSoundFont("SoundFont missing sdta/smpl chunk".to_owned())
    })?;

    Ok(ParsedSfChunks {
        info_subchunks,
        smpl: smpl_data,
        pdta_subchunks,
        is_sf3: major_version >= 3 || has_vorbis_sample,
    })
}

fn transcode_sf3_to_sf2(chunks: &ParsedSfChunks<'_>) -> Result<Vec<u8>, MidistageError> {
    let shdr_raw = chunks
        .pdta_subchunks
        .iter()
        .find(|(id, _)| id == b"shdr")
        .map(|(_, data)| *data)
        .ok_or_else(|| {
            MidistageError::InvalidSoundFont("SoundFont missing pdta/shdr chunk".to_owned())
        })?;

    if shdr_raw.len() % SHDR_STRIDE != 0 || shdr_raw.len() < SHDR_STRIDE {
        return Err(MidistageError::InvalidSoundFont(format!(
            "invalid shdr byte length: {}",
            shdr_raw.len()
        )));
    }

    let total_records = shdr_raw.len() / SHDR_STRIDE;
    let live_records = total_records.saturating_sub(1);

    let mut new_smpl: Vec<u8> = Vec::with_capacity(chunks.smpl.len().saturating_mul(4));
    let mut new_shdr: Vec<u8> = Vec::with_capacity(shdr_raw.len());

    for idx in 0..live_records {
        let rec = &shdr_raw[idx * SHDR_STRIDE..(idx + 1) * SHDR_STRIDE];
        let start = read_u32_le(rec, 20)? as usize;
        let end = read_u32_le(rec, 24)? as usize;
        let start_loop = read_u32_le(rec, 28)?;
        let end_loop = read_u32_le(rec, 32)?;
        let sample_type = read_u16_le(rec, 44)?;

        let new_start_frames = (new_smpl.len() / 2) as u32;
        let (decoded_frames, rel_loop_start, rel_loop_end) = if (sample_type & SF3_VORBIS_FLAG) != 0
        {
            if end < start || end > chunks.smpl.len() {
                return Err(MidistageError::InvalidSoundFont(format!(
                    "SF3 sample #{idx} byte range {start}..{end} out of bounds (smpl len {})",
                    chunks.smpl.len()
                )));
            }
            let vorbis_slice = &chunks.smpl[start..end];
            let pcm = decode_vorbis_mono_i16(vorbis_slice).map_err(|err| {
                MidistageError::InvalidSoundFont(format!(
                    "failed to decode SF3 Ogg Vorbis sample #{idx}: {err}"
                ))
            })?;
            let frames = pcm.len() as u32;
            new_smpl.reserve(pcm.len() * 2 + SF2_PAD_FRAMES * 2);
            for sample in pcm {
                new_smpl.extend_from_slice(&sample.to_le_bytes());
            }
            new_smpl.resize(new_smpl.len() + SF2_PAD_FRAMES * 2, 0);
            let ls = start_loop.min(frames);
            let le = end_loop.min(frames).max(ls);
            (frames, ls, le)
        } else {
            // Uncompressed sample inside an SF3 file: support standard SF2 sample-index offsets,
            // with defensive fallback to byte offsets if end * 2 exceeds smpl length.
            let (byte_start, byte_end, is_sample_indexed) = if end >= start
                && end.saturating_mul(2) <= chunks.smpl.len()
            {
                (start * 2, end * 2, true)
            } else if end >= start && end <= chunks.smpl.len() {
                let even_len = (end - start) & !1;
                (start, start + even_len, false)
            } else {
                return Err(MidistageError::InvalidSoundFont(format!(
                    "SF3 uncompressed sample #{idx} range {start}..{end} out of bounds"
                )));
            };

            let raw_pcm = &chunks.smpl[byte_start..byte_end];
            let frames = (raw_pcm.len() / 2) as u32;
            new_smpl.extend_from_slice(raw_pcm);
            new_smpl.resize(new_smpl.len() + SF2_PAD_FRAMES * 2, 0);
            let ls = if is_sample_indexed {
                start_loop.saturating_sub(start as u32).min(frames)
            } else {
                start_loop.min(frames)
            };
            let le = if is_sample_indexed {
                end_loop.saturating_sub(start as u32).min(frames).max(ls)
            } else {
                end_loop.min(frames).max(ls)
            };
            (frames, ls, le)
        };

        let new_end_frames = new_start_frames.saturating_add(decoded_frames);
        let new_start_loop = new_start_frames.saturating_add(rel_loop_start);
        let new_end_loop = new_start_frames.saturating_add(rel_loop_end);
        let cleared_type = sample_type & !SF3_VORBIS_FLAG;

        new_shdr.extend_from_slice(&rec[0..20]);
        new_shdr.extend_from_slice(&new_start_frames.to_le_bytes());
        new_shdr.extend_from_slice(&new_end_frames.to_le_bytes());
        new_shdr.extend_from_slice(&new_start_loop.to_le_bytes());
        new_shdr.extend_from_slice(&new_end_loop.to_le_bytes());
        new_shdr.extend_from_slice(&rec[36..44]);
        new_shdr.extend_from_slice(&cleared_type.to_le_bytes());
    }

    // Preserve EOS sentinel record verbatim.
    new_shdr.extend_from_slice(&shdr_raw[live_records * SHDR_STRIDE..]);

    // Rebuild INFO chunk with ifil downgraded cleanly to SF2.01 (2, 1).
    let mut info_body = Vec::new();
    let mut wrote_ifil = false;
    for (id, data) in &chunks.info_subchunks {
        if id == b"ifil" {
            write_chunk(&mut info_body, b"ifil", &[2, 0, 1, 0]);
            wrote_ifil = true;
        } else {
            write_chunk(&mut info_body, id, data);
        }
    }
    if !wrote_ifil {
        write_chunk(&mut info_body, b"ifil", &[2, 0, 1, 0]);
    }
    let info_list = wrap_list(b"INFO", &info_body);

    // Rebuild sdta with decoded 16-bit smpl (drop sm24 since sample offsets were rebased).
    let mut sdta_body = Vec::with_capacity(new_smpl.len() + 16);
    write_chunk(&mut sdta_body, b"smpl", &new_smpl);
    let sdta_list = wrap_list(b"sdta", &sdta_body);

    // Rebuild pdta keeping all tables except updated shdr.
    let mut pdta_body = Vec::new();
    for (id, data) in &chunks.pdta_subchunks {
        if id == b"shdr" {
            write_chunk(&mut pdta_body, b"shdr", &new_shdr);
        } else {
            write_chunk(&mut pdta_body, id, data);
        }
    }
    let pdta_list = wrap_list(b"pdta", &pdta_body);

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

fn decode_vorbis_mono_i16(ogg_bytes: &[u8]) -> Result<Vec<i16>, String> {
    if ogg_bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut reader = OggStreamReader::new(Cursor::new(ogg_bytes)).map_err(|e| format!("{e:?}"))?;
    let channels = usize::from(reader.ident_hdr.audio_channels.max(1));
    let mut out: Vec<i16> = Vec::new();
    while let Some(packet) = reader.read_dec_packet_itl().map_err(|e| format!("{e:?}"))? {
        if channels == 1 {
            out.extend_from_slice(&packet);
        } else {
            out.extend(packet.iter().step_by(channels).copied());
        }
    }
    Ok(out)
}

type Subchunk<'a> = ([u8; 4], &'a [u8]);

fn iter_subchunks(data: &[u8]) -> Result<Vec<Subchunk<'_>>, MidistageError> {
    let mut out = Vec::new();
    let mut pos = 0_usize;
    while pos + 8 <= data.len() {
        let id = read_fourcc(data, pos)?;
        let len = read_u32_le(data, pos + 4)? as usize;
        let start = pos + 8;
        let end = start
            .checked_add(len)
            .ok_or_else(|| MidistageError::InvalidSoundFont("subchunk overflow".to_owned()))?;
        if end > data.len() {
            return Err(MidistageError::InvalidSoundFont(
                "truncated SoundFont subchunk".to_owned(),
            ));
        }
        out.push((id, &data[start..end]));
        pos = end + (len & 1);
    }
    Ok(out)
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

fn read_fourcc(data: &[u8], offset: usize) -> Result<[u8; 4], MidistageError> {
    let slice = data.get(offset..offset + 4).ok_or_else(|| {
        MidistageError::InvalidSoundFont("unexpected EOF reading fourcc".to_owned())
    })?;
    Ok([slice[0], slice[1], slice[2], slice[3]])
}

fn read_u16_le(data: &[u8], offset: usize) -> Result<u16, MidistageError> {
    let slice = data.get(offset..offset + 2).ok_or_else(|| {
        MidistageError::InvalidSoundFont("unexpected EOF reading u16".to_owned())
    })?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(data: &[u8], offset: usize) -> Result<u32, MidistageError> {
    let slice = data.get(offset..offset + 4).ok_or_else(|| {
        MidistageError::InvalidSoundFont("unexpected EOF reading u32".to_owned())
    })?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
