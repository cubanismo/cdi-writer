/// Audio track input handling: raw binary files and WAV files.
///
/// WAV files are validated for CD-audio compatibility:
///   44100 Hz, 16-bit, stereo (little-endian PCM).
/// No format conversion is performed; non-compatible files are rejected.
///
/// Files whose PCM data length is not a whole multiple of 2352 bytes are
/// silently padded to the next sector boundary with zero bytes (silence).
/// A warning is printed to stderr when this happens.

use crate::cdi::{
    AUDIO_SECTOR_SIZE,
};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("I/O error reading '{path}': {source}")]
    Io {
        path: String,
        #[source]
        source: io::Error,
    },

    #[error("WAV file '{path}' is not valid: {reason}")]
    InvalidWav { path: String, reason: String },

    #[error(
        "WAV file '{path}' is not CD-audio compatible: expected 44100 Hz / 16-bit / stereo, \
         got {sample_rate} Hz / {bits_per_sample}-bit / {channels} channel(s). \
         Conversion is not supported."
    )]
    IncompatibleFormat {
        path: String,
        sample_rate: u32,
        bits_per_sample: u16,
        channels: u16,
    },
}

/// Describes a single audio track's data source after validation.
#[derive(Debug)]
pub struct AudioSource {
    /// Path to the source file.
    pub path: String,
    /// Offset within the file where PCM data begins (0 for raw, >0 for WAV).
    pub data_offset: u64,
    /// Length of PCM data in bytes as stored in the file (may not be sector-aligned).
    pub data_bytes: u64,
    /// Number of zero bytes to append after the file data to reach a sector boundary.
    pub pad_bytes: u32,
    /// Total length including padding, in CD sectors.
    pub sectors: u32,
    /// Whether the data should be byte-swapped when copying it to the image file
    pub swap: bool,
}

/// Inspect a file and return an `AudioSource` describing it.
///
/// Detection logic:
///   - If the extension is `.wav` (case-insensitive): parse and validate WAV header.
///   - Otherwise: treat as raw 2352-byte-per-sector PCM binary.
pub fn open_audio_source(path: &str) -> Result<AudioSource, AudioError> {
    let p = Path::new(path);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    if ext == "wav" {
        open_wav(path)
    } else {
        open_raw(path)
    }
}

// WAV/RIFF

/// Four-CC tag helpers
fn read_tag<R: Read>(r: &mut R) -> io::Result<[u8; 4]> {
    let mut tag = [0u8; 4];
    r.read_exact(&mut tag)?;
    Ok(tag)
}

fn read_u32_le<R: Read>(r: &mut R) -> io::Result<u32> {
    let mut buf = [0u8; 4];
    r.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_u16_le<R: Read>(r: &mut R) -> io::Result<u16> {
    let mut buf = [0u8; 2];
    r.read_exact(&mut buf)?;
    Ok(u16::from_le_bytes(buf))
}

// Standard CD audio: 44100 Hz, 16-bit, stereo = 176400 bytes/sec.
// One sector = 1/75 second → 176400/75 = 2352 bytes. ✓

/// Standard CD audio: 44100 Hz
const CD_SAMPLE_RATE: u32 = 44100;
/// Standard CD audio: 16-bit
const CD_BITS_PER_SAMPLE: u16 = 16;
/// Standard CD audio: stereo
const CD_CHANNELS: u16 = 2;
/// 44100 Hz * (16-bit/2-bytes per sample) * (2 channels) = 176400 bytes/sec
const CD_BYTE_RATE: u32 = 176400;
/// 16 bits per sample * 2 channels / 8 = 4 byte block alignment
const CD_BLOCK_ALIGN: u16 = 4;

fn open_wav(path: &str) -> Result<AudioSource, AudioError> {
    let file = File::open(path).map_err(|e| AudioError::Io {
        path: path.to_string(),
        source: e,
    })?;
    let mut r = BufReader::new(file);

    let invalid = |reason: &str| AudioError::InvalidWav {
        path: path.to_string(),
        reason: reason.to_string(),
    };
    let io_err = |e: io::Error| AudioError::Io {
        path: path.to_string(),
        source: e,
    };

    // RIFF header
    let riff_tag = read_tag(&mut r).map_err(io_err)?;
    if &riff_tag != b"RIFF" {
        return Err(invalid("missing RIFF tag"));
    }
    let _riff_size = read_u32_le(&mut r).map_err(io_err)?;

    let wave_tag = read_tag(&mut r).map_err(io_err)?;
    if &wave_tag != b"WAVE" {
        return Err(invalid("missing WAVE tag"));
    }

    // Scan chunks until we find fmt and data
    let mut audio_format: Option<u16> = None;
    let mut channels: Option<u16> = None;
    let mut sample_rate: Option<u32> = None;
    let mut byte_rate: Option<u32> = None;
    let mut block_align: Option<u16> = None;
    let mut bits_per_sample: Option<u16> = None;
    let mut data_offset: Option<u64> = None;
    let mut data_size: Option<u32> = None;

    loop {
        let tag = match read_tag(&mut r) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(io_err(e)),
        };
        let chunk_size = read_u32_le(&mut r).map_err(io_err)?;

        match &tag {
            b"fmt " => {
                if chunk_size < 16 {
                    return Err(invalid("fmt chunk too small"));
                }
                audio_format = Some(read_u16_le(&mut r).map_err(io_err)?);
                channels = Some(read_u16_le(&mut r).map_err(io_err)?);
                sample_rate = Some(read_u32_le(&mut r).map_err(io_err)?);
                byte_rate = Some(read_u32_le(&mut r).map_err(io_err)?);
                block_align = Some(read_u16_le(&mut r).map_err(io_err)?);
                bits_per_sample = Some(read_u16_le(&mut r).map_err(io_err)?);
                // Skip any extra fmt bytes
                if chunk_size > 16 {
                    r.seek(SeekFrom::Current((chunk_size - 16) as i64))
                        .map_err(io_err)?;
                }
            }
            b"data" => {
                let pos = r
                    .seek(SeekFrom::Current(0))
                    .map_err(io_err)?;
                data_offset = Some(pos);
                data_size = Some(chunk_size);
                break; // data chunk is always last; stop here
            }
            _ => {
                // Skip unknown chunks (LIST, INFO, etc.)
                let skip = chunk_size as i64 + (chunk_size & 1) as i64; // RIFF chunks are word-aligned
                r.seek(SeekFrom::Current(skip)).map_err(io_err)?;
            }
        }
    }

    // Validate all fields are present
    let audio_format = audio_format.ok_or_else(|| invalid("no fmt chunk found"))?;
    let channels = channels.unwrap();
    let sample_rate = sample_rate.unwrap();
    let byte_rate = byte_rate.unwrap();
    let block_align = block_align.unwrap();
    let bits_per_sample = bits_per_sample.unwrap();
    let data_offset = data_offset.ok_or_else(|| invalid("no data chunk found"))?;
    let data_size = data_size.unwrap();

    // PCM format check (audio_format == 1)
    if audio_format != 1 {
        return Err(invalid(&format!(
            "audio format {audio_format} is not PCM (expected 1)"
        )));
    }

    // CD-audio compatibility
    if sample_rate != CD_SAMPLE_RATE
        || bits_per_sample != CD_BITS_PER_SAMPLE
        || channels != CD_CHANNELS
    {
        return Err(AudioError::IncompatibleFormat {
            path: path.to_string(),
            sample_rate,
            bits_per_sample,
            channels,
        });
    }

    // Sanity-check derived fields
    if byte_rate != CD_BYTE_RATE {
        return Err(invalid(&format!(
            "byte_rate field is {byte_rate}, expected {CD_BYTE_RATE}"
        )));
    }
    if block_align != CD_BLOCK_ALIGN {
        return Err(invalid(&format!(
            "block_align field is {block_align}, expected {CD_BLOCK_ALIGN}"
        )));
    }

    let data_bytes = data_size as u64;
    let (pad_bytes, sectors) = compute_padding(path, data_bytes);

    Ok(AudioSource {
        path: path.to_string(),
        data_offset,
        data_bytes,
        pad_bytes,
        sectors,
        swap: false,
    })
}

// Raw binary

fn open_raw(path: &str) -> Result<AudioSource, AudioError> {
    let metadata = std::fs::metadata(path).map_err(|e| AudioError::Io {
        path: path.to_string(),
        source: e,
    })?;
    let data_bytes = metadata.len();
    let (pad_bytes, sectors) = compute_padding(path, data_bytes);
    Ok(AudioSource {
        path: path.to_string(),
        data_offset: 0,
        data_bytes,
        pad_bytes,
        sectors,
        swap: true,
    })
}

// Common - Shared between raw binaries and WAV/RIFF audio files

/// Compute the number of padding bytes needed to reach the next sector boundary,
/// and the total sector count after padding.  Emits a warning if padding is
/// needed.
///
/// Emulate cdrecord's track-at-once behavior by always adding 2 extra sectors of
/// padding on top of the above.
fn compute_padding(path: &str, data_bytes: u64) -> (u32, u32) {
    let sector_size = AUDIO_SECTOR_SIZE as u64;
    let remainder = data_bytes % sector_size;
    let (pad, sectors) = if remainder != 0 {
        let pad = sector_size - remainder;
        eprintln!(
            "warning: '{path}' is not a whole number of sectors              ({data_bytes} bytes, remainder {remainder});              padding with {pad} zero bytes to reach a sector boundary"
        );
        let sectors = ((data_bytes + pad) / sector_size) as u32;
        (pad as u32, sectors)
    } else {
        (0, (data_bytes / sector_size) as u32)
    };

    // Always add two extra sectors of padding, just like cdrecord's
    // track-at-once mode
    (pad + (AUDIO_SECTOR_SIZE * 2), sectors + 2)
}

/// Copy data from `source` into `writer`, appending any needed padding.
pub fn copy_audio_data<W: io::Write>(
    source: &AudioSource,
    writer: &mut W,
) -> Result<(), AudioError> {
    let mut file = File::open(&source.path).map_err(|e| AudioError::Io {
        path: source.path.clone(),
        source: e,
    })?;
    file.seek(SeekFrom::Start(source.data_offset))
        .map_err(|e| AudioError::Io {
            path: source.path.clone(),
            source: e,
        })?;

    let mut remaining = source.data_bytes;
    let mut buf = vec![0u8; 65536];
    while remaining > 0 {
        let to_read = remaining.min(buf.len() as u64) as usize;

        file.read_exact(&mut buf[..(to_read)])
            .map_err(|e| AudioError::Io {
                path: source.path.clone(),
                source: e,
            })?;

        if source.swap {
            // If an odd number of bytes were read, zero out the next byte before
            // swapping. This will never overrun, because a full-buffer read will
            // always read an even number of bytes.
            assert!(((to_read & 1) == 0) || to_read < buf.len());
            if (to_read & 1) != 0 {
                buf[to_read] = 0
            }

            // Swap the bytes in each 16-bit word
            let byte_pairs = (to_read + 1) >> 1;
            for i in 0..byte_pairs {
                buf.swap(i * 2, (i * 2) + 1);
            }
        }

        writer.write_all(&buf[..to_read]).map_err(|e| AudioError::Io {
            path: source.path.clone(),
            source: e,
        })?;
        remaining -= to_read as u64;
    }

    // Write silence padding to reach the next sector boundary.
    if source.pad_bytes > 0 {
        let silence = vec![0u8; source.pad_bytes as usize];
        writer.write_all(&silence).map_err(|e| AudioError::Io {
            path: source.path.clone(),
            source: e,
        })?;
    }

    Ok(())
}
