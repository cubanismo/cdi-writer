/// CDI image writer: takes a completed `DiscLayout` and emits a .cdi file.

use crate::audio::copy_audio_data;
use crate::cdi::{
    MediumType, SessionType, SectorType, TrackMode,
    AUDIO_SECTOR_SIZE, PREGAP_SECTORS
};
use crate::layout::DiscLayout;
use byteorder::{WriteBytesExt, LE};
use std::io::{self, BufWriter, Write};
use std::path::Path;

/// Write a CDI image to a file
///
/// CDI images are laid out as follows:
///
/// 1 - Track data
/// 2 - Descriptor structure
///
pub fn write_cdi<P: AsRef<Path>>(
    layout: &DiscLayout,
    output_path: P,
) -> io::Result<()> {
    let out_file = std::fs::File::create(&output_path)?;
    let mut w = BufWriter::new(out_file);

    // Part 1: track data
    for session in &layout.sessions {
        // Note session lead-in data is not included in the CDI image
            
        for track in &session.tracks {
            // Write silence for any pregap sectors
            if track.pregap_sectors > 0 {
                write_silence(&mut w, track.pregap_sectors)?;
            }

            // Write actual audio
            copy_audio_data(&track.source, &mut w).map_err(|e| {
                io::Error::new(io::ErrorKind::Other, format!("{e}"))
            })?;

            if !track.is_last_in_session {
                write_silence(&mut w, PREGAP_SECTORS)?;
            }
        };

        // Note session lead-out data is not included in CDI image files
    }

    // Part 2: descriptor block
    //
    // Build the descriptor in memory first using a Vec<u8>. Then flush it
    // to disc.
    let mut desc: Vec<u8> = Vec::new();

    let num_sessions = layout.sessions.len() as u8;
    let num_all_tracks: u8 = layout
        .sessions
        .iter()
        .map(|s| s.tracks.len() as u8)
        .sum();

    // Use the output path's basename as the CDI filename header field.
    // DiscJuggler seems to store a full path instead, but that includes too
    // much potentially personally identifiable information for my taste.
    let cdi_name = output_path
        .as_ref()
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("output.cdi")
        .to_string();

    // First byte: number of sessions
    desc.write_u8(num_sessions)?;

    // Session descriptors + track descriptors (plus one trailing empty session)
    for (si, session) in layout.sessions.iter().enumerate() {
        // Session descriptor
        write_session_descriptor(&mut desc, session.tracks.len() as u8)?;

        // Track descriptors
        for track in &session.tracks {
            write_track_descriptor(
                &mut desc,
                num_all_tracks,
                &cdi_name,
                layout.capacity_sectors,
                track.pregap_sectors,
                track.body_sectors,
                si as u32,
                track.disc_track_idx,
                track.is_last_in_session,
                session.session_type.clone(),
                track.start_lba,
            )?;
        }
    }

    // Trailing empty session descriptor (0 tracks)
    write_session_descriptor(&mut desc, 0)?;

    // Disc descriptor
    write_disc_descriptor(
        &mut desc,
        num_all_tracks,
        &cdi_name,
        layout.capacity_sectors,
        layout.total_audio_bytes,
    )?;

    // Descriptor length field (4 bytes, LE) — includes itself
    let descriptor_length = (desc.len() + 4) as u32;
    desc.write_u32::<LE>(descriptor_length)?;

    // Flush descriptor to file
    w.write_all(&desc)?;
    w.flush()?;

    Ok(())
}

/// Write `sectors` worth of silence (zero bytes) at 2352 bytes per sector.
fn write_silence<W: Write>(w: &mut W, sectors: u32) -> io::Result<()> {
    let buf = vec![0u8; AUDIO_SECTOR_SIZE as usize];
    for _ in 0..sectors {
        w.write_all(&buf)?;
    }
    Ok(())
}

//
// Undeciphered but known fixed byte patterns used in the CDI descriptor struct
//

/// First 12 bytes of every track/disc header (bytes 0-11 are fixed; 12-15 vary).
pub const HEADER_PREFIX: [u8; 12] = [
    0xFF, 0xFF, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF,
];

/// 29 post-filename bytes in the header (bytes 0-22 known, 23-26 = disc capacity, 27-28 known).
/// We write the known bytes; disc capacity and medium type are filled in separately.
pub const POST_FILENAME_KNOWN: &[u8] = &[
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // [0..10]
    0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // [11..21]
    0x80, // [22]
    // [23..26] = disc capacity (u32 LE) – filled by caller
    // [27..28] = 0x00 0x00
];

//
// Writer helpers
//

/// Write the common track/disc header.
///
/// Layout:
///   12 bytes  fixed prefix
///    3 bytes  variable (bytes 12-14)  – zeroed
///    1 byte   disc_tracks
///    1 byte   filename_length
///   filename_length bytes  filename
///   23 bytes  known post-filename fields
///    4 bytes  disc_capacity, in sectors (u32 LE)
///    2 bytes  0x00 0x00
///    2 bytes  medium_type (u16 LE)
fn write_header<W: Write>(
    w: &mut W,
    disc_tracks: u8,
    filename: &str,
    disc_capacity_sectors: u32,
) -> io::Result<()> {
    // Bytes 0-11: fixed prefix
    w.write_all(&HEADER_PREFIX)?;

    // Bytes 12-14: variable (observed zeros in many files)
    w.write_all(&[0x00, 0x00, 0x00])?;

    // Byte 15: total track count
    w.write_u8(disc_tracks)?;

    // Byte 16: filename length
    let name_bytes = filename.as_bytes();
    w.write_u8(name_bytes.len() as u8)?;

    // Filename (variable)
    w.write_all(name_bytes)?;

    // 23 known post-filename bytes
    w.write_all(POST_FILENAME_KNOWN)?;

    // Bytes 23-26 relative to post-filename: disc capacity in sectors
    // XXX WRONG! This is the capacity of the physical disc the image
    //            was read from or could be written to: 330,000 for a
    //            standard 74-minute/650MB CD, 360,000 for a larger
    //            80-minute/700MB CD.
    w.write_u32::<LE>(disc_capacity_sectors)?;

    // Bytes 27-28
    w.write_all(&[0x00, 0x00])?;

    // Bytes 29-30: medium type
    w.write_u16::<LE>(MediumType::CD as u16)?;

    Ok(())
}

/// Write a 15-byte session descriptor.
///
/// Layout (observed from parser):
///   byte 0:  0x00
///   byte 1:  num_tracks
///   bytes 2-8:  0x00
///   byte 9:  0x01
///   bytes 10-12: 0x00
///   byte 13: 0xFF
///   byte 14: 0xFF
pub fn write_session_descriptor<W: Write>(w: &mut W, num_tracks: u8) -> io::Result<()> {
    w.write_u8(0x00)?;
    w.write_u8(num_tracks)?;
    w.write_all(&[0x00; 7])?;
    w.write_u8(0x01)?;
    w.write_all(&[0x00; 3])?;
    w.write_u8(0xFF)?;
    w.write_u8(0xFF)?;
    Ok(())
}

/// Write a track descriptor.
///
/// `pregap_sectors` is the length of the index-0 pregap (typically 150 for the
/// first track in a session, included in previous track for subsequent tracks).
/// `is_last_in_session` controls byte 93 of the 99-byte tail and byte 87 (session type).
#[allow(clippy::too_many_arguments)]
fn write_track_descriptor<W: Write>(
    w: &mut W,
    num_all_tracks: u8,
    filename: &str,
    medium_capacity_sectors: u32,
    pregap_sectors: u32,
    track_length_sectors: u32,
    session_idx: u32,
    track_idx: u32,
    is_last_in_session: bool,
    session_type: SessionType,
    start_sector: u32,
) -> io::Result<()> {
    // Common header structure
    write_header(w, num_all_tracks, filename, medium_capacity_sectors)?;

    // Number of indices: 2 - pregap, track body.
    w.write_u16::<LE>(2)?;

    // Index 0: pregap length in sectors
    w.write_u32::<LE>(pregap_sectors)?;
    // Index 1: track body length in sectors
    w.write_u32::<LE>(track_length_sectors)?;

    // CD-TEXT block count
    w.write_u32::<LE>(0)?;

    // CD-TEXT blocks would go here.

    // 2 undeciphered zero bytes
    w.write_all(&[0x00, 0x00])?;

    w.write_u32::<LE>(TrackMode::Audio as u32)?;

    // 4 undeciphered zero bytes
    w.write_all(&[0x00; 4])?;

    w.write_u32::<LE>(session_idx)?;
    w.write_u32::<LE>(track_idx)?;

    // First sector of track, including pregap
    w.write_u32::<LE>(start_sector - pregap_sectors)?;

    // Total track length, including pregap
    w.write_u32::<LE>(track_length_sectors + pregap_sectors)?;

    // 16 undeciphered zero bytes
    w.write_all(&[0x00; 16])?;

    w.write_u32::<LE>(SectorType::Audio as u32)?;

    // Track CTL: 0 = audio, no pre-emphasis, stereo
    w.write_u32::<LE>(0x00)?;

    // 9 bytes: 0x00 + repeated track_length (u32 LE) + 4×0x00
    w.write_u8(0x00)?;
    w.write_u32::<LE>(track_length_sectors + pregap_sectors)?;
    w.write_all(&[0x00; 4])?;

    // ISRC (12 bytes) + ISRC valid flag
    w.write_all(&[0x00; 12])?;
    w.write_u32::<LE>(0)?;

    // The remaining 99 bytes of the header is largely undeciphered.
    w.write_u8(0x00)?;
    w.write_all(&[0xff; 8])?;
    w.write_u32::<LE>(0x00000001)?;
    w.write_u32::<LE>(0x00000080)?;
    w.write_u32::<LE>(0x00000002)?;
    w.write_u32::<LE>(0x00000010)?;
    w.write_u16::<LE>(0xac44)?;
    w.write_all(&[0x00; 44])?;
    w.write_u32::<LE>(0xffffffff)?;
    w.write_all(&[0x00; 12])?;
    w.write_u8(session_type as u8)?;
    w.write_all(&[0x00; 5])?;
    w.write_u8(if is_last_in_session { 0x00 } else { 0x01 })?;
    w.write_u8(0)?;
    if is_last_in_session {
        w.write_u32::<LE>(start_sector + track_length_sectors)?;
    } else {
        w.write_u32::<LE>(0xffff0000)?;
    }
    Ok(())
}

/// Write the disc descriptor block that follows all session/track descriptors.
fn write_disc_descriptor<W: Write>(
    w: &mut W,
    num_all_tracks: u8,
    filename: &str,
    disc_capacity_sectors: u32,
    total_audio_bytes: u64,
) -> io::Result<()> {
    // Header (same structure as track headers)
    write_header(w, num_all_tracks, filename, disc_capacity_sectors)?;

    // Consumed discOverall disc length in bytes (u32 LE)
    // Saturate to u32 for discs that fit on a CD.
    // XXX WRONG! This is the number of sectors utilized on the disc by this
    //     CD image file, not including the first lead-in (4500 sectors) or
    //     the last lead-out (6750 secctors for single-session discs, 2250
    //     sectors for multi-session discs). As a sanity check: This number
    //     minus the number of other lead-in and lead-out required for the
    //     sessions represented in the descriptors, multiplied by 2352, plus the
    //     total size of the descriptor structure (including its size field)
    //     should be exactly equal to the size of the image file.
    //
    w.write_u32::<LE>(total_audio_bytes.min(u32::MAX as u64) as u32)?;

    // Volume ID length (1 byte) = 0  (no ISO9660 volume for pure audio discs)
    w.write_u8(0)?;

    // 9 bytes: known pattern after volume ID
    w.write_all(&[0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00])?;

    // MCN (13 bytes) + MCN valid flag (u32 LE = 0)
    w.write_all(&[0x00; 13])?;
    w.write_u32::<LE>(0)?;

    // CD-TEXT length (u32 LE = 0)
    w.write_u32::<LE>(0)?;

    // 8 bytes: known pattern after CD-TEXT
    w.write_all(&[
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ])?;

    // Image format version number - This corresponds to DiscJuggler v3.5+
    w.write_u32::<LE>(0x80000006)?;

    Ok(())
}
