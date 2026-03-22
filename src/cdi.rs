/// CDI format structures and constants
///
/// The constants and structures here are built up by analyzing the cdirip and
/// libmirage projects, as well as inspecting CDI files created by DiscJuggler.
///
/// High-level layout of a v3.5+ .cdi file:
///
///   [raw audio/data for all tracks, concatenated]
///   [descriptor block, ending in LE 32-bit length field]
///
/// The audio data includes pregap data, but not lead-in/lead-out data
///
/// The descriptor block is laid out as follows:
///   [u8: number of sessions]
///   for each session (plus one trailing empty session):
///     [15-byte session header]
///     for each track in session:
///       [track descriptor (~228B. Varies due to filename/indices/CD-TEXT)]
///   [disc descriptor (~114 bytes, similarly variable)]
///   [u32 LE: descriptor length  ← the very last 4 bytes of the file]

//
// Medium / session / track / sector constants
//

/// CD-ROM medium type written into header medium-type field
#[repr(u16)]
pub enum MediumType {
    #[allow(dead_code)]
    DVD = 0x0038,
    CD = 0x0098,
}

/// Track mode values (4-byte LE field).
#[repr(u32)]
pub enum TrackMode {
    Audio = 0,
    #[allow(dead_code)]
    Mode1 = 1,
    #[allow(dead_code)]
    Mode2Mixed = 2,
}

/// Session type values (byte 87 of the 99-byte tail of each track descriptor)
#[repr(u8)]
#[derive(Clone)]
pub enum SessionType {
    CDDA = 0x00,
    #[allow(dead_code)]
    CDROM = 0x01,
    #[allow(dead_code)]
    CDROMXA = 0x02,
}

/// Read mode values (4-byte LE field).
#[repr(u32)]
pub enum SectorType {
    #[allow(dead_code)]
    Mode1 = 0, // 2048 bytes. TrackMode::Mode1
    #[allow(dead_code)]
    Mode2 = 1, // 2336 bytes. TrackMode::Mode2
    Audio = 2, // 2352 bytes. TrackMode::Audio or raw sectors
    #[allow(dead_code)]
    Raw16 = 3, // 2352 + 16 Q subchannel. raw sectors
    #[allow(dead_code)]
    Raw96 = 4, // 2352 + 96 PW subchannel. raw sectors
}

/// Sector size for raw audio.
pub const AUDIO_SECTOR_SIZE: u32 = 2352;

/// Standard 2-second (150-sector) pregap for the first tracks in a session
pub const PREGAP_SECTORS: u32 = 150;
