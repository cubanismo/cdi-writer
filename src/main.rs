/// cdi-writer: Assemble a .cdi image from raw binary or WAV audio tracks.

mod audio;
mod cdi;
mod layout;
mod writer;

use audio::open_audio_source;
use layout::build_layout;
use writer::write_cdi;

// Command line parameter parsing

struct Args {
    output: String,
    /// One inner Vec per disc session, ordered.
    sessions: Vec<Vec<String>>,
}

fn print_usage() {
    eprintln!(concat!(
        "Usage: cdi-writer -o <output.cdi> [TRACK...] [--session TRACK...] ...\n",
        "\n",
        "Options:\n",
        "  -o, --output <file>   Output .cdi file path (required)\n",
        "  --session TRACK...    Start a new session; consumes all following\n",
        "                        track file arguments until the next flag\n",
        "  -h, --help            Show this help message\n",
        "  -V, --version         Show version\n",
        "\n",
        "Input files:\n",
        "  *.wav   Must be 44100 Hz / 16-bit / stereo PCM. Validated; not converted.\n",
        "  other   Treated as raw 2352-byte-per-sector CD audio binary.\n",
        "          File size must be a whole multiple of 2352 bytes.\n",
        "\n",
        "Examples:\n",
        "  # Single session\n",
        "  cdi-writer -o disc.cdi track1.wav track2.raw\n",
        "\n",
        "  # Two sessions, space-separated track lists per --session\n",
        "  cdi-writer -o disc.cdi --session track1.wav track2.wav --session track3.wav"
    ));
}

fn parse_args() -> Result<Args, String> {
    let mut parser = lexopt::Parser::from_env();

    let mut output: Option<String> = None;
    // We build sessions as we go.  `current` accumulates tracks for the
    // session currently being filled; it is pushed to `sessions` whenever
    // a new --session flag is seen or at the end of parsing.
    let mut sessions: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();

    use lexopt::prelude::*;

    while let Some(arg) = parser.next().map_err(|e| e.to_string())? {
        match arg {
            Short('o') | Long("output") => {
                output = Some(parser.value().map_err(|e| e.to_string())?.string().map_err(|e| e.to_string())?);
            }
            Short('h') | Long("help") => {
                print_usage();
                std::process::exit(0);
            }
            Short('V') | Long("version") => {
                println!("cdi-writer {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            Long("session") => {
                // Commit whatever we have in `current` as the previous session
                // (even if empty — we'll validate later).
                sessions.push(std::mem::take(&mut current));
                // Now consume all remaining values for this session.
                // lexopt's `values()` returns an iterator that stops at the
                // next flag, which is exactly the behaviour we want.
                for val in parser.values().map_err(|e| e.to_string())? {
                    current.push(val.string().map_err(|e| e.to_string())?);
                }
            }
            Value(v) => {
                // Positional argument — goes into the current (possibly first) session.
                current.push(v.string().map_err(|e| e.to_string())?);
            }
            _ => return Err(format!("unexpected argument: {}", arg.unexpected())),
        }
    }

    // Commit the last (or only) session.
    sessions.push(current);

    // Drop any leading empty session that results from --session being the
    // very first flag (nothing before it).
    let sessions: Vec<Vec<String>> = sessions.into_iter().filter(|s| !s.is_empty()).collect();

    let output = output.ok_or_else(|| "missing required option: -o / --output".to_string())?;

    Ok(Args { output, sessions })
}

// Program entry point

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}");
            eprintln!("Run with --help for usage information.");
            std::process::exit(1);
        }
    };

    if args.sessions.is_empty() {
        eprintln!("error: no track files specified.");
        eprintln!("Run with --help for usage information.");
        std::process::exit(1);
    }

    // Validate and open all audio sources
    let mut sessions_sources: Vec<Vec<audio::AudioSource>> = Vec::new();

    for (si, paths) in args.sessions.iter().enumerate() {
        let mut sources: Vec<audio::AudioSource> = Vec::new();
        for path in paths {
            match open_audio_source(path) {
                Ok(src) => {
                    println!(
                        "  session {}, track {}: {} ({} sectors, {:.1} sec)",
                        si + 1,
                        sources.len() + 1,
                        path,
                        src.sectors,
                        src.sectors as f64 / 75.0
                    );
                    sources.push(src);
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }
        sessions_sources.push(sources);
    }

    // Build disc layout (TOC)
    let layout = match build_layout(sessions_sources) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };

    let total_tracks: usize = layout.sessions.iter().map(|s| s.tracks.len()).sum();
    println!(
        "\nDisc layout: {} session(s), {} track(s), {:.1} MiB of audio data",
        layout.sessions.len(),
        total_tracks,
        layout.total_audio_bytes as f64 / (1024.0 * 1024.0),
    );
    for (si, session) in layout.sessions.iter().enumerate() {
        println!("  Session {}:", si + 1);
        for track in &session.tracks {
            println!(
                "    Track {:2}: LBA {:6}  pregap {:3}  length {:6} sectors  {}",
                track.disc_track_idx + 1,
                track.start_lba - track.pregap_sectors,
                track.pregap_sectors,
                track.body_sectors,
                track.source.path,
            );
        }
    }

    // Write the .cdi image
    println!("\nWriting {}...", args.output);
    match write_cdi(&layout, &args.output) {
        Ok(()) => println!("Done."),
        Err(e) => {
            eprintln!("error writing CDI: {e}");
            std::process::exit(1);
        }
    }
}
