/// Disc layout: builds the in-memory TOC from user-supplied session/track specs
/// before any bytes are written to disk.

use crate::audio::AudioSource;
use crate::cdi::{
    PREGAP_SECTORS, SessionType
};

/// Each session requires a 4500-sector lead in
const LEAD_IN_SECTORS: u32 = 4500;

/// The first session of a disk has a 6750-sector lead out
const FIRST_SESSION_LEAD_OUT_SECTORS: u32 = 6750;

/// Subsequent sessions of a disk have a 2250-sector lead out
const OTHER_SESSION_LEAD_OUT_SECTORS: u32 = 2250;

/// One track inside a session.
pub struct TrackLayout {
    pub source: AudioSource,
    /// Length of pregap (index 0) in sectors.
    /// Typically 150 for the first track in a session, 0 for others.
    pub pregap_sectors: u32,
    /// Length of the audio body (index 1) in sectors.
    pub body_sectors: u32,
    /// Absolute LBA of the first sector of the audio body (index 1).
    pub start_lba: u32,
    /// 0-based index of this track within the whole disc (used in descriptor).
    pub disc_track_idx: u32,
    /// Whether this is the last track in its session.
    pub is_last_in_session: bool,
}

/// One session.
pub struct SessionLayout {
    pub tracks: Vec<TrackLayout>,
    pub session_type: SessionType,
}

/// Full disc layout.
pub struct DiscLayout {
    pub sessions: Vec<SessionLayout>,
    /// Total audio bytes in image
    pub total_audio_bytes: u64,
    /// Capacity of the disc in sectors (all lead-ins/outs, pregaps, and bodies)
    pub capacity_sectors: u32,
}

/// Build a `DiscLayout` from validated `AudioSource`s, grouped by session.
///
/// LBA accounting (matches how libmirage / DiscJuggler counts):
///   - The disc starts at logical sector -150 (the 150-sector lead-in).
///   - The first audio body (track 1 index 1) therefore starts at LBA 0.
///   - Each subsequent track follows immediately (with optional pregap embedded
///     in the LBA count of its predecessor's run, if desired, but DiscJuggler
///     images appear to use an in-track pregap stored in index[0] length).
pub fn build_layout(
    sessions: Vec<Vec<AudioSource>>,
) -> Result<DiscLayout, String> {
    if sessions.is_empty() {
        return Err("at least one session is required".into());
    }

    let mut session_layouts: Vec<SessionLayout> = Vec::new();
    let mut current_lba: u32 = 0; // LBA 0 = first sector after lead-in
    let mut disc_track_idx: u32 = 0;
    let mut total_audio_sectors: u32 = 0;
    let mut current_session: u32 = 0;

    for (session_idx, sources) in sessions.into_iter().enumerate() {
        if sources.is_empty() {
            return Err(format!("session {} has no tracks", session_idx + 1));
        }

        // CDI images don't appear to include the lead in sectors of the first
        // session.
        if current_session != 0 {
            current_lba += LEAD_IN_SECTORS;
            total_audio_sectors += LEAD_IN_SECTORS;
        }

        let num_tracks = sources.len();
        let mut track_layouts: Vec<TrackLayout> = Vec::new();

        for (track_pos, source) in sources.into_iter().enumerate() {
            // The first track in a session gets a 150-sector pregap (index 0).
            // Additional tracks get no pregap (their index-0 is 0 sectors).
            let pregap = if track_pos == 0 { PREGAP_SECTORS } else { 0 };
            let is_last = track_pos == num_tracks - 1;

            // All tracks but the last in a session have the following
            // track's pregap appended to them.
            let body_sectors = if is_last {
                source.sectors
            } else {
                source.sectors + PREGAP_SECTORS
            };

            // The start_lba is the LBA of index 1 (the audio body start).
            // Pregap sectors are counted before this point but stored in the
            // index[0] length field of the descriptor; they are physically
            // present in the image as silence before the body data.
            // For simplicity we advance LBA by pregap + body.
            let start_lba = current_lba + pregap;

            track_layouts.push(TrackLayout {
                source,
                pregap_sectors: pregap,
                body_sectors,
                start_lba,
                disc_track_idx,
                is_last_in_session: is_last,
            });

            current_lba = start_lba + body_sectors;
            total_audio_sectors += body_sectors;
            disc_track_idx += 1;
        }

        match current_session {
            0 => {
                current_lba += FIRST_SESSION_LEAD_OUT_SECTORS;
                total_audio_sectors += FIRST_SESSION_LEAD_OUT_SECTORS
            },
            _ => {
                current_lba += OTHER_SESSION_LEAD_OUT_SECTORS;
                total_audio_sectors += OTHER_SESSION_LEAD_OUT_SECTORS
            },
        };

        session_layouts.push(SessionLayout {
            tracks: track_layouts,
            session_type: SessionType::CDDA,
        });
        current_session += 1;
    }

    let total_audio_bytes = total_audio_sectors as u64 * 2352;
    // Capacity = lead-in + everything up to the last written sector
    let capacity_sectors = LEAD_IN_SECTORS + current_lba;

    Ok(DiscLayout {
        sessions: session_layouts,
        total_audio_bytes,
        capacity_sectors,
    })
}
