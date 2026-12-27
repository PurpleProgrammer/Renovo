//! Makes quiet audio files louder (or loud ones quieter) without touching
//! their sound: every channel of a file gets the same gain, so stereo and
//! surround balance stay as they are.
//!
//! The work is done by FFmpeg, which has to be installed. Each file is first
//! measured (loudness after EBU R 128 in LUFS, and its true peak), then the
//! gain is worked out for the whole batch ([`plan`]), then each file is
//! written anew with that gain ([`apply`]).
//!
//! Only lossless files are handled (FLAC and WAV): they are decoded and
//! encoded again without loss. A lossy file would lose quality each time.

use crate::tracks::command;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

pub const LOUDNESS_EXT: &[&str] = &["flac", "wav"];

/// A gain smaller than this is not worth writing a file anew.
const SMALLEST_GAIN: f64 = 0.1;
/// Below this FFmpeg found nothing to measure: the file is silent.
const SILENCE: f64 = -69.9;

/// Where FFmpeg is installed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ffmpeg {
    pub program: PathBuf,
}

fn exe() -> &'static str {
    if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }
}

impl Ffmpeg {
    /// Looks at `setting` (the folder that holds ffmpeg, or the program
    /// itself; may be empty), then on the PATH, then where the usual
    /// installers put it.
    pub fn find(setting: &str) -> Option<Ffmpeg> {
        let mut places: Vec<PathBuf> = Vec::new();
        let setting = setting.trim().trim_matches('"');
        if !setting.is_empty() {
            let given = PathBuf::from(setting);
            if given.is_file() {
                return Some(Ffmpeg { program: given });
            }
            places.push(given.join("bin"));
            places.push(given);
        }
        if let Some(path) = std::env::var_os("PATH") {
            places.extend(std::env::split_paths(&path));
        }
        places.extend(default_places());
        places
            .into_iter()
            .map(|dir| dir.join(exe()))
            .find(|program| program.is_file())
            .map(|program| Ffmpeg { program })
    }

    /// The version, e.g. "ffmpeg version 7.1".
    pub fn version(&self) -> Option<String> {
        let output = command(&self.program)
            .arg("-version")
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let line = text.lines().next()?.trim();
        let line = line.split(" Copyright").next().unwrap_or(line).trim();
        (!line.is_empty()).then(|| line.to_string())
    }
}

fn default_places() -> Vec<PathBuf> {
    let mut places = Vec::new();
    if cfg!(windows) {
        // winget puts a link here; a program started before the installation
        // does not have it on its PATH yet.
        if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
            places.push(PathBuf::from(dir).join(r"Microsoft\WinGet\Links"));
        }
        for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
            if let Some(dir) = std::env::var_os(var) {
                places.push(PathBuf::from(&dir).join(r"ffmpeg\bin"));
                places.push(PathBuf::from(&dir).join(r"FFmpeg\bin"));
            }
        }
        if let Some(dir) = std::env::var_os("ProgramData") {
            places.push(PathBuf::from(dir).join(r"chocolatey\bin"));
        }
        if let Some(dir) = std::env::var_os("USERPROFILE") {
            places.push(PathBuf::from(dir).join(r"scoop\shims"));
        }
        places.push(PathBuf::from(r"C:\ffmpeg\bin"));
    } else if cfg!(target_os = "macos") {
        places.push(PathBuf::from("/opt/homebrew/bin"));
        places.push(PathBuf::from("/usr/local/bin"));
    } else {
        places.push(PathBuf::from("/usr/bin"));
        places.push(PathBuf::from("/usr/local/bin"));
    }
    places
}

/// The lossless audio files among `paths`; folders are searched, with
/// `recursive` also their subfolders.
pub fn find(paths: &[PathBuf], recursive: bool) -> Vec<PathBuf> {
    crate::engine::expand_paths(paths, recursive, crate::engine::Mode::General)
        .into_iter()
        .filter(|p| LOUDNESS_EXT.contains(&crate::media::extension(p).as_str()))
        .filter(|p| !is_work_file(p))
        .collect()
}

/// What FFmpeg found out about a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Measured {
    /// Integrated loudness in LUFS; `None` for a silent file.
    pub loudness: Option<f64>,
    /// True peak in dBFS, the highest of all channels; `None` for a silent file.
    pub peak: Option<f64>,
    /// Playing time in seconds; 0 when unknown.
    pub seconds: f64,
    /// The audio codec as FFmpeg names it: `flac`, `pcm_s24le`, ...
    pub codec: String,
    /// The sample format as FFmpeg names it: `s16`, `s32`, ...
    pub sample_format: String,
    /// The channels as FFmpeg names them: `stereo`, `5.1`, `7.1`, ...
    pub channels: String,
}

/// What is treated as one piece and gets one gain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// All files of a folder get the same gain: quiet and loud pieces of an
    /// album keep their distance.
    #[default]
    Album,
    /// Each file is brought to the target on its own.
    File,
}

/// What happens when the gain would push the peaks over the ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Peaks {
    /// The gain is lowered until the highest peak fits. The sound stays
    /// exactly as it was; the target may not be reached.
    #[default]
    Lower,
    /// The full gain is applied and a limiter holds back the few peaks that
    /// would go over the ceiling.
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// The loudness to reach, in LUFS.
    pub target: f64,
    pub scope: Scope,
    pub peaks: Peaks,
    /// The highest peak allowed afterwards, in dBFS.
    pub ceiling: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            target: -18.0,
            scope: Scope::Album,
            peaks: Peaks::Lower,
            ceiling: -1.0,
        }
    }
}

impl Options {
    /// The options with values FFmpeg can work with.
    pub fn checked(self) -> Options {
        let number = |value: f64, low: f64, high: f64, or: f64| {
            if value.is_finite() {
                value.clamp(low, high)
            } else {
                or
            }
        };
        Options {
            target: number(self.target, -60.0, -5.0, -18.0),
            ceiling: number(self.ceiling, -12.0, 0.0, -1.0),
            ..self
        }
    }
}

/// The gain one file gets, and what that makes of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gain {
    /// The gain that is applied, in dB.
    pub gain: f64,
    /// The gain that would reach the target; larger than `gain` when the
    /// peaks left no more room.
    pub wanted: f64,
    /// A limiter holds back peaks.
    pub limiter: bool,
    /// Loudness and peak to expect afterwards.
    pub loudness: f64,
    pub peak: f64,
    /// The highest peak allowed, in dBFS: where the limiter holds.
    pub ceiling: f64,
    /// Whether the file changes at all.
    pub change: bool,
}

fn down(value: f64) -> f64 {
    (value * 10.0 + 1e-9).floor() / 10.0
}

fn round(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// The loudness of several files played one after the other: the mean of
/// their energy, each file counting by its playing time.
pub fn together(files: &[&Measured]) -> Option<f64> {
    let mut energy = 0.0;
    let mut time = 0.0;
    for (loudness, seconds) in files
        .iter()
        .filter_map(|m| m.loudness.map(|l| (l, m.seconds.max(1.0))))
    {
        energy += seconds * 10f64.powf(loudness / 10.0);
        time += seconds;
    }
    (time > 0.0).then(|| round(10.0 * (energy / time).log10()))
}

/// Works out the gain for each file. With [`Scope::Album`] the files of one
/// folder share a gain. A silent file, or a folder of them, gets `None`.
pub fn plan(files: &[(&Path, &Measured)], options: Options) -> Vec<Option<Gain>> {
    let options = options.checked();
    let mut groups: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();
    for (index, (path, _)) in files.iter().enumerate() {
        let key = match options.scope {
            Scope::Album => path.parent().map(PathBuf::from).unwrap_or_default(),
            Scope::File => PathBuf::from(index.to_string()),
        };
        groups.entry(key).or_default().push(index);
    }
    let mut gains: Vec<Option<Gain>> = vec![None; files.len()];
    for members in groups.values() {
        let measured: Vec<&Measured> = members.iter().map(|&i| files[i].1).collect();
        let Some(loudness) = together(&measured) else {
            continue;
        };
        let peak = measured
            .iter()
            .filter_map(|m| m.peak)
            .fold(f64::NEG_INFINITY, f64::max);
        let wanted = round(options.target - loudness);
        let room = options.ceiling - peak;
        let (gain, limiter) = match options.peaks {
            // Never the other way: a file that is to get louder and has no
            // room left stays as it is.
            Peaks::Lower if wanted > 0.0 => (down(wanted.min(room)).max(0.0), false),
            Peaks::Limit if wanted > room => (wanted, wanted > 0.0),
            _ => (wanted, false),
        };
        let change = gain.abs() >= SMALLEST_GAIN;
        let gain = if change { gain } else { 0.0 };
        for &index in members {
            let own = files[index].1;
            let after = own.peak.map(|p| p + gain).unwrap_or(f64::NEG_INFINITY);
            gains[index] = Some(Gain {
                gain,
                wanted,
                limiter: limiter && change,
                loudness: round(own.loudness.unwrap_or(-70.0) + gain),
                peak: round(if limiter {
                    after.min(options.ceiling)
                } else {
                    after
                })
                .max(-99.0),
                ceiling: options.ceiling,
                change,
            });
        }
    }
    gains
}

/// The folder a file's result goes to inside `output`. Files from several
/// folders keep the name of their own folder, so that two albums do not end
/// up in one.
pub fn target_folder(output: &Path, path: &Path, several: bool) -> PathBuf {
    match path.parent().and_then(|p| p.file_name()) {
        Some(folder) if several => output.join(folder),
        _ => output.to_path_buf(),
    }
}

/// Whether the files lie in more than one folder.
pub fn several_folders<P: AsRef<Path>>(paths: &[P]) -> bool {
    let mut parents = paths.iter().map(|p| p.as_ref().parent());
    let first = parents.next().flatten();
    parents.any(|p| p != first)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// The file was written anew with the gain.
    Written,
    /// Nothing to change; the file was copied to the other folder as it is.
    Copied,
    /// Nothing to change, nothing done.
    Unchanged,
}

/// What [`apply`] did to one file, and what the history needs to take it back.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Applied {
    pub outcome: Outcome,
    /// Where the result is: the file itself, or its copy in the other folder.
    pub target: PathBuf,
    /// For [`crate::history::note`]; `None` when nothing was done.
    #[serde(skip)]
    pub change: Option<crate::history::Change>,
}

/// Seconds from FFmpeg's `00:03:21.45`.
fn seconds(text: &str) -> Option<f64> {
    let mut total = 0.0;
    for part in text.trim().split(':') {
        total = total * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(total)
}

/// Codec, sample format and channels from a line such as
/// `Stream #0:0: Audio: flac, 48000 Hz, 5.1, s32 (24 bit)`.
fn parse_stream(line: &str) -> Option<(String, String, String)> {
    let rest = line.split_once("Audio: ")?.1;
    let mut fields = rest.split(", ");
    let codec = fields.next()?.split_whitespace().next()?.to_string();
    let _rate = fields.next()?;
    let channels = fields.next()?.trim().to_string();
    let format = fields
        .next()?
        .split_whitespace()
        .next()?
        .trim_end_matches('p')
        .to_string();
    Some((codec, format, channels))
}

/// A value in LUFS or dBFS from a line of the summary; `None` for `-inf`.
fn level(line: &str, label: &str) -> Option<Option<f64>> {
    let rest = line.trim().strip_prefix(label)?;
    let value = rest.split_whitespace().next()?;
    Some(value.parse::<f64>().ok().filter(|v| v.is_finite()))
}

/// Reads what FFmpeg wrote while it measured a file.
fn parse_measurement(log: &str) -> Result<Measured, String> {
    let input = log.split("Output #0").next().unwrap_or(log);
    let (codec, sample_format, channels) = input
        .lines()
        .filter(|l| l.trim_start().starts_with("Stream #"))
        .find_map(parse_stream)
        .ok_or("no_audio")?;
    let seconds = input
        .lines()
        .find_map(|l| l.trim().strip_prefix("Duration: "))
        .and_then(|rest| seconds(rest.split(',').next()?))
        .unwrap_or(0.0);
    let summary = log
        .rsplit("Summary:")
        .next()
        .filter(|_| log.contains("Summary:"));
    let summary = summary.ok_or("unreadable")?;
    let loudness = summary
        .lines()
        .find_map(|l| level(l, "I:"))
        .ok_or("unreadable")?
        .filter(|&l| l > SILENCE);
    let peak = summary
        .lines()
        .find_map(|l| level(l, "Peak:"))
        .ok_or("unreadable")?;
    Ok(Measured {
        loudness,
        peak: if loudness.is_some() { peak } else { None },
        seconds,
        codec,
        sample_format,
        channels,
    })
}

/// Runs FFmpeg, passes on how far it is (in percent of `seconds`; found in
/// its own output when 0) and returns what it wrote, or what it complained
/// about.
fn run(
    tool: &Ffmpeg,
    args: &[OsString],
    seconds: f64,
    mut progress: impl FnMut(u8),
) -> Result<String, String> {
    let mut child = command(&tool.program)
        .args([
            "-hide_banner",
            "-nostdin",
            "-nostats",
            "-progress",
            "pipe:1",
        ])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    // Both pipes are read at once: a full one would stop FFmpeg.
    let length = Arc::new(Mutex::new(seconds));
    let log = child.stderr.take().map(|stderr| {
        let length = Arc::clone(&length);
        std::thread::spawn(move || {
            let mut text = String::new();
            let mut reader = BufReader::new(stderr);
            let mut bytes = Vec::new();
            while matches!(reader.read_until(b'\n', &mut bytes), Ok(n) if n > 0) {
                let line = String::from_utf8_lossy(&bytes).into_owned();
                bytes.clear();
                if let Some(found) = line
                    .trim()
                    .strip_prefix("Duration: ")
                    .and_then(|rest| self::seconds(rest.split(',').next()?))
                {
                    let mut length = length.lock().unwrap();
                    if *length <= 0.0 {
                        *length = found;
                    }
                }
                text.push_str(&line);
            }
            text
        })
    });
    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Some(micros) = line
                .strip_prefix("out_time_us=")
                .and_then(|n| n.trim().parse::<f64>().ok())
            else {
                continue;
            };
            let length = *length.lock().unwrap();
            if length > 0.0 {
                progress((micros / 10_000.0 / length).clamp(0.0, 100.0) as u8);
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let log = log
        .and_then(|thread| thread.join().ok())
        .unwrap_or_default();
    if status.success() {
        return Ok(log);
    }
    Err(log
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty() && *l != "Conversion failed!")
        .map(|l| {
            // "[flac @ 0x55…] message": the message is what matters.
            l.rsplit_once("] ")
                .map_or(l, |(_, message)| message)
                .to_string()
        })
        .unwrap_or_else(|| "ffmpeg_failed".into()))
}

/// Measures loudness and peak of a file. `progress` hears the percentage.
///
/// Fails with `no_audio`, `unreadable`, or what FFmpeg says.
pub fn measure(tool: &Ffmpeg, path: &Path, progress: impl FnMut(u8)) -> Result<Measured, String> {
    let args: Vec<OsString> = vec![
        "-i".into(),
        path.into(),
        "-map".into(),
        "0:a:0".into(),
        "-af".into(),
        // The values for each tenth of a second are not wanted, only the summary.
        "ebur128=peak=true:framelog=verbose".into(),
        "-f".into(),
        "null".into(),
        "-".into(),
    ];
    match run(tool, &args, 0.0, progress) {
        Ok(log) => parse_measurement(&log),
        Err(e) if e.contains("matches no streams") => Err("no_audio".into()),
        Err(_) => Err("unreadable".into()),
    }
}

/// The filter that applies the gain.
fn filter(gain: &Gain, latency: bool) -> String {
    if !gain.limiter {
        return format!("volume={:.1}dB", gain.gain);
    }
    // The gain is applied in floating point, where nothing clips, and the
    // limiter then holds back what is over the ceiling, on all channels alike.
    let limit = 10f64.powf(gain.ceiling / 20.0).clamp(0.0625, 1.0);
    let mut text = format!(
        "volume=volume={:.1}dB:precision=double,alimiter=limit={limit:.4}:level=false",
        gain.gain
    );
    if latency {
        text.push_str(":latency=true");
    }
    text
}

/// How the audio is encoded again so that it stays what it was.
fn encoding(path: &Path, measured: &Measured) -> Result<Vec<OsString>, String> {
    let mut args: Vec<OsString> = vec!["-c:a".into()];
    match crate::media::extension(path).as_str() {
        "flac" if measured.codec == "flac" => {
            args.push("flac".into());
            let format = if measured.sample_format == "s16" {
                "s16"
            } else {
                "s32"
            };
            args.extend(["-sample_fmt".into(), format.into()]);
        }
        "wav" if measured.codec.starts_with("pcm_") => {
            args.push(measured.codec.clone().into());
            // Past 4 GB a WAV file needs the RF64 header.
            args.extend(["-rf64".into(), "auto".into()]);
        }
        _ => return Err("not_lossless".into()),
    }
    Ok(args)
}

/// Tags that state a gain for the file as it was; they no longer fit.
const STALE_TAGS: &[&str] = &[
    "REPLAYGAIN_TRACK_GAIN",
    "REPLAYGAIN_TRACK_PEAK",
    "REPLAYGAIN_ALBUM_GAIN",
    "REPLAYGAIN_ALBUM_PEAK",
    "REPLAYGAIN_REFERENCE_LOUDNESS",
    "R128_TRACK_GAIN",
    "R128_ALBUM_GAIN",
];

fn write_args(
    input: &Path,
    output: &Path,
    measured: &Measured,
    gain: &Gain,
    latency: bool,
) -> Result<Vec<OsString>, String> {
    let mut args: Vec<OsString> = vec![
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-i".into(),
        input.into(),
        // The sound, and a cover picture if there is one; tags come along.
        "-map".into(),
        "0:a".into(),
        "-map".into(),
        "0:v?".into(),
        "-c:v".into(),
        "copy".into(),
        "-af".into(),
        filter(gain, latency).into(),
    ];
    args.extend(encoding(input, measured)?);
    for tag in STALE_TAGS {
        args.extend(["-metadata".into(), format!("{tag}=").into()]);
    }
    args.push(output.into());
    Ok(args)
}

/// The file FFmpeg writes to before it takes its place.
fn work_file(target: &Path) -> PathBuf {
    let stem = target.file_stem().unwrap_or_default().to_string_lossy();
    let ext = target.extension().unwrap_or_default().to_string_lossy();
    target.with_file_name(format!("{stem}.loudness-part.{ext}"))
}

fn is_work_file(path: &Path) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.ends_with(".loudness-part"))
}

/// Writes one file anew with its gain.
///
/// With `folder` the result goes there under the same name and the original
/// stays; a file without a change is copied, so that the folder is complete.
/// Without it the new file takes the original's place, and the original goes
/// to the recycle bin. On a drive without one the original stays and the new
/// file is removed again (`no_trash`), unless `without_trash` allows
/// deleting it for good.
///
/// `progress` hears the percentage while the file is written.
///
/// Fails with a code: `target_exists`, `not_lossless`, `no_trash`, or what
/// FFmpeg says.
pub fn apply(
    tool: &Ffmpeg,
    path: &Path,
    measured: &Measured,
    gain: &Gain,
    folder: Option<&Path>,
    without_trash: bool,
    mut progress: impl FnMut(u8),
) -> Result<Applied, String> {
    let file_name = path.file_name().ok_or("bad_path")?;
    let target = folder.map(|dir| dir.join(file_name));
    if let Some(target) = &target {
        if target.exists() {
            return Err("target_exists".into());
        }
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
    }
    if !gain.change {
        let Some(target) = target else {
            return Ok(Applied {
                outcome: Outcome::Unchanged,
                target: path.to_path_buf(),
                change: None,
            });
        };
        if let Err(e) = std::fs::copy(path, &target) {
            // No half-written copy stays behind, e.g. on a full drive.
            let _ = std::fs::remove_file(&target);
            return Err(e.to_string());
        }
        return Ok(Applied {
            outcome: Outcome::Copied,
            change: Some(crate::history::Change {
                from: path.to_path_buf(),
                to: target.clone(),
                replaced: false,
                lost: false,
                tracks: None,
            }),
            target,
        });
    }

    let part = work_file(target.as_deref().unwrap_or(path));
    if part.exists() {
        std::fs::remove_file(&part).map_err(|e| e.to_string())?;
    }
    let written = write_args(path, &part, measured, gain, true).and_then(|args| {
        match run(tool, &args, measured.seconds, &mut progress) {
            // An FFmpeg before 5.1 does not know how to make up for the
            // limiter's delay; the few milliseconds are then left in.
            Err(e) if gain.limiter && e.contains("latency") => {
                let args = write_args(path, &part, measured, gain, false)?;
                run(tool, &args, measured.seconds, &mut progress)
            }
            other => other,
        }
    });
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    let (place, lost) = match &target {
        Some(target) => (target.clone(), false),
        None => match crate::history::discard(path, without_trash) {
            Ok(lost) => (path.to_path_buf(), lost),
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                return Err(e);
            }
        },
    };
    std::fs::rename(&part, &place).map_err(|e| e.to_string())?;
    Ok(Applied {
        outcome: Outcome::Written,
        change: Some(crate::history::Change {
            from: path.to_path_buf(),
            to: place.clone(),
            replaced: target.is_none() && !lost,
            lost,
            tracks: None,
        }),
        target: place,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured(loudness: f64, peak: f64) -> Measured {
        Measured {
            loudness: Some(loudness),
            peak: Some(peak),
            seconds: 200.0,
            codec: "flac".into(),
            sample_format: "s32".into(),
            channels: "5.1".into(),
        }
    }

    fn silent() -> Measured {
        Measured {
            loudness: None,
            peak: None,
            ..measured(0.0, 0.0)
        }
    }

    fn options(target: f64, scope: Scope, peaks: Peaks) -> Options {
        Options {
            target,
            scope,
            peaks,
            ceiling: -1.0,
        }
    }

    const LOG: &str = "\
Input #0, flac, from 'a.flac':
  Metadata:
    title           : Test
  Duration: 00:03:21.50, start: 0.000000, bitrate: 2990 kb/s
  Stream #0:0: Audio: flac, 96000 Hz, 5.1(side), s32 (24 bit)
  Stream #0:1: Video: mjpeg (Baseline), yuvj420p, 600x600 (attached pic)
Stream mapping:
  Stream #0:0 -> #0:0 (flac (native) -> pcm_s16le (native))
Output #0, null, to 'pipe:':
  Stream #0:0: Audio: pcm_s16le, 96000 Hz, 5.1(side), s16, 9216 kb/s
[Parsed_ebur128_0 @ 0x55] Summary:

  Integrated loudness:
    I:         -20.0 LUFS
    Threshold: -30.6 LUFS

  Loudness range:
    LRA:         9.1 LU

  True peak:
    Peak:       -6.7 dBFS
";

    #[test]
    fn reads_what_ffmpeg_measured() {
        let m = parse_measurement(LOG).unwrap();
        assert_eq!(m.loudness, Some(-20.0));
        assert_eq!(m.peak, Some(-6.7));
        assert_eq!(m.seconds, 201.5);
        assert_eq!(m.codec, "flac");
        assert_eq!(m.sample_format, "s32");
        assert_eq!(m.channels, "5.1(side)");
    }

    #[test]
    fn reads_wav_and_silence() {
        let log = LOG
            .replace(
                "Audio: flac, 96000 Hz, 5.1(side), s32 (24 bit)",
                "Audio: pcm_s24le ([1][0][0][0] / 0x0001), 44100 Hz, stereo, s32 (24 bit), 2116 kb/s",
            )
            .replace("-20.0 LUFS", "-70.0 LUFS")
            .replace("-6.7 dBFS", "-inf dBFS");
        let m = parse_measurement(&log).unwrap();
        assert_eq!(m.codec, "pcm_s24le");
        assert_eq!(m.channels, "stereo");
        assert_eq!((m.loudness, m.peak), (None, None));
    }

    #[test]
    fn a_log_without_summary_or_sound_is_no_measurement() {
        let cut = LOG.split("[Parsed_ebur128").next().unwrap();
        assert_eq!(parse_measurement(cut).unwrap_err(), "unreadable");
        assert_eq!(
            parse_measurement("Input #0, image2, from 'a.flac':\n").unwrap_err(),
            "no_audio"
        );
    }

    #[test]
    fn each_file_reaches_the_target_when_the_peaks_leave_room() {
        let (a, b) = (measured(-20.0, -9.0), measured(-24.0, -12.0));
        let files = [(Path::new("/m/a.flac"), &a), (Path::new("/m/b.flac"), &b)];
        let gains = plan(&files, options(-16.0, Scope::File, Peaks::Lower));
        let a = gains[0].as_ref().unwrap();
        assert_eq!(
            (a.gain, a.loudness, a.peak, a.limiter),
            (4.0, -16.0, -5.0, false)
        );
        let b = gains[1].as_ref().unwrap();
        assert_eq!((b.gain, b.loudness, b.peak), (8.0, -16.0, -4.0));
    }

    #[test]
    fn the_highest_peak_holds_the_gain_back() {
        // The album of the first test run: 6 dB were too much for four files.
        let a = measured(-20.0, -6.7);
        let b = measured(-20.2, -3.5);
        let files = [(Path::new("/m/a.flac"), &a), (Path::new("/m/b.flac"), &b)];
        let gains = plan(&files, options(-14.0, Scope::Album, Peaks::Lower));
        for gain in gains.iter().flatten() {
            assert_eq!(gain.gain, 2.5);
            assert_eq!(gain.wanted, 6.1);
            assert!(!gain.limiter && gain.change);
        }
        assert_eq!(gains[1].as_ref().unwrap().peak, -1.0);
        assert_eq!(gains[0].as_ref().unwrap().loudness, -17.5);
    }

    #[test]
    fn the_limiter_takes_the_full_gain() {
        let a = measured(-20.0, -6.7);
        let b = measured(-20.2, -3.5);
        let files = [(Path::new("/m/a.flac"), &a), (Path::new("/m/b.flac"), &b)];
        let gains = plan(&files, options(-14.0, Scope::Album, Peaks::Limit));
        let (a, b) = (gains[0].as_ref().unwrap(), gains[1].as_ref().unwrap());
        assert_eq!((a.gain, b.gain), (6.1, 6.1));
        assert!(a.limiter && b.limiter);
        assert_eq!((a.peak, b.peak), (-1.0, -1.0));
        // Enough room: no limiter.
        let quiet = measured(-30.0, -20.0);
        let gains = plan(
            &[(Path::new("/m/q.flac"), &quiet)],
            options(-20.0, Scope::Album, Peaks::Limit),
        );
        assert!(!gains[0].as_ref().unwrap().limiter);
    }

    #[test]
    fn albums_are_folders_and_keep_their_inner_distances() {
        let loud = measured(-12.0, -1.0);
        let soft = measured(-22.0, -10.0);
        let other = measured(-25.0, -7.0);
        let files = [
            (Path::new("/m/one/1.flac"), &loud),
            (Path::new("/m/one/2.flac"), &soft),
            (Path::new("/m/two/1.flac"), &other),
        ];
        let gains = plan(&files, options(-18.0, Scope::Album, Peaks::Lower));
        let (a, b, c) = (
            gains[0].as_ref().unwrap(),
            gains[1].as_ref().unwrap(),
            gains[2].as_ref().unwrap(),
        );
        assert_eq!(a.gain, b.gain);
        assert!(a.gain < 0.0, "the album is louder than the target");
        assert!((a.loudness - b.loudness - 10.0).abs() < 1e-6);
        assert_eq!(
            c.gain, 6.0,
            "limited by its own peak, not by the other album"
        );
    }

    #[test]
    fn a_file_without_room_is_not_made_quieter_instead() {
        let hot = measured(-22.0, -0.2);
        let gains = plan(
            &[(Path::new("/m/h.flac"), &hot)],
            options(-16.0, Scope::File, Peaks::Lower),
        );
        let gain = gains[0].as_ref().unwrap();
        assert_eq!((gain.gain, gain.change), (0.0, false));
        assert_eq!(gain.loudness, -22.0);
    }

    #[test]
    fn silence_gets_no_gain_of_its_own_but_follows_its_album() {
        let (music, gap) = (measured(-20.0, -8.0), silent());
        let alone = plan(
            &[(Path::new("/m/gap.flac"), &gap)],
            options(-16.0, Scope::File, Peaks::Lower),
        );
        assert_eq!(alone, [None]);
        let files = [
            (Path::new("/m/a.flac"), &music),
            (Path::new("/m/gap.flac"), &gap),
        ];
        let gains = plan(&files, options(-16.0, Scope::Album, Peaks::Lower));
        assert_eq!(gains[1].as_ref().unwrap().gain, 4.0);
    }

    #[test]
    fn played_together_long_files_count_more() {
        let mut long = measured(-10.0, -1.0);
        long.seconds = 900.0;
        let mut short = measured(-30.0, -1.0);
        short.seconds = 100.0;
        let all = together(&[&long, &short]).unwrap();
        assert!((-10.6..=-10.3).contains(&all), "{all}");
        assert_eq!(together(&[&silent()]), None);
    }

    #[test]
    fn the_filter_is_a_plain_gain_unless_a_limiter_is_needed() {
        let mut gain = Gain {
            gain: 2.5,
            wanted: 6.0,
            limiter: false,
            loudness: -17.5,
            peak: -1.0,
            ceiling: -1.0,
            change: true,
        };
        assert_eq!(filter(&gain, true), "volume=2.5dB");
        gain.gain = -3.0;
        assert_eq!(filter(&gain, true), "volume=-3.0dB");
        gain.gain = 6.0;
        gain.limiter = true;
        assert_eq!(
            filter(&gain, true),
            "volume=volume=6.0dB:precision=double,alimiter=limit=0.8913:level=false:latency=true"
        );
        assert!(!filter(&gain, false).contains("latency"));
    }

    #[test]
    fn the_file_stays_what_it_was() {
        let strings = |args: Vec<OsString>| -> Vec<String> {
            args.iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let mut m = measured(-20.0, -6.0);
        assert_eq!(
            strings(encoding(Path::new("a.flac"), &m).unwrap()),
            ["-c:a", "flac", "-sample_fmt", "s32"]
        );
        m.sample_format = "s16".into();
        assert_eq!(
            strings(encoding(Path::new("a.FLAC"), &m).unwrap())[3],
            "s16"
        );
        m.codec = "pcm_s24le".into();
        assert_eq!(
            strings(encoding(Path::new("a.wav"), &m).unwrap()),
            ["-c:a", "pcm_s24le", "-rf64", "auto"]
        );
        m.codec = "adpcm_ms".into();
        assert_eq!(
            encoding(Path::new("a.wav"), &m).unwrap_err(),
            "not_lossless"
        );
        assert_eq!(
            encoding(Path::new("a.mp3"), &m).unwrap_err(),
            "not_lossless"
        );
    }

    #[test]
    fn several_albums_keep_their_folders_in_the_target() {
        let one = [Path::new("/m/one/1.flac"), Path::new("/m/one/2.flac")];
        let two = [Path::new("/m/one/1.flac"), Path::new("/m/two/1.flac")];
        assert!(!several_folders(&one));
        assert!(several_folders(&two));
        assert_eq!(
            target_folder(Path::new("/out"), one[0], false),
            Path::new("/out")
        );
        assert_eq!(
            target_folder(Path::new("/out"), two[1], true),
            Path::new("/out/two")
        );
    }

    #[test]
    fn work_files_are_not_found() {
        assert!(is_work_file(Path::new("/x/Song.loudness-part.flac")));
        assert!(!is_work_file(Path::new("/x/Song.flac")));
        assert_eq!(
            work_file(Path::new("/x/Song.flac")),
            Path::new("/x/Song.loudness-part.flac")
        );
    }

    #[test]
    fn options_are_kept_within_what_ffmpeg_takes() {
        let odd = Options {
            target: f64::NAN,
            ceiling: 3.0,
            ..Options::default()
        }
        .checked();
        assert_eq!((odd.target, odd.ceiling), (-18.0, 0.0));
    }
}
