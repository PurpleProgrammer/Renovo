//! Runs FFmpeg for real. Skipped where it is not installed.

use file_renamer_core::history;
use file_renamer_core::loudness::{self, Ffmpeg, Method, Options, Outcome, Peaks, Scope};
use std::path::{Path, PathBuf};
use std::process::Command;

fn tool() -> Option<Ffmpeg> {
    let tool = Ffmpeg::find("");
    if tool.is_none() {
        eprintln!("FFmpeg not installed, test skipped");
    }
    tool
}

/// Six seconds of noise in 5.1 and 24 bit, with a title and a ReplayGain tag.
/// `volume` sets how loud it is, in dB.
fn sample(tool: &Ffmpeg, dir: &Path, name: &str, volume: i32) -> PathBuf {
    let out = dir.join(name);
    let status = Command::new(&tool.program)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg(format!(
            "anoisesrc=d=6:c=pink:a=0.5:seed=7,volume={volume}dB"
        ))
        .args(["-ac", "6", "-channel_layout", "5.1", "-ar", "48000"])
        .args(["-sample_fmt", "s32", "-metadata", "title=Noise"])
        .args(["-metadata", "REPLAYGAIN_TRACK_GAIN=+3.00 dB"])
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success());
    out
}

fn options(target: f64, peaks: Peaks) -> Options {
    Options {
        target,
        scope: Scope::Album,
        peaks,
        ceiling: -1.0,
        method: Method::Sound,
    }
}

fn tags(path: &Path) -> Vec<(String, String)> {
    use lofty::file::TaggedFileExt;
    let file = lofty::read_from_path(path).unwrap();
    let Some(tag) = file.primary_tag() else {
        return Vec::new();
    };
    tag.items()
        .filter_map(|item| {
            let key = format!("{:?}", item.key());
            item.value().text().map(|v| (key, v.to_string()))
        })
        .collect()
}

#[test]
fn measures_a_file() {
    let Some(tool) = tool() else { return };
    let dir = tempfile::tempdir().unwrap();
    let file = sample(&tool, dir.path(), "a.flac", -20);
    let mut steps = Vec::new();
    let m = loudness::measure(&tool, &file, |n| steps.push(n)).unwrap();
    let loud = m.loudness.unwrap();
    assert!((-45.0..-15.0).contains(&loud), "{loud}");
    assert!(m.peak.unwrap() > loud && m.peak.unwrap() < 0.0);
    assert_eq!(m.codec, "flac");
    assert_eq!(m.sample_format, "s32");
    assert_eq!(m.channels, "5.1");
    assert!((m.seconds - 6.0).abs() < 0.1);
    assert!(steps.last().is_some_and(|&n| n >= 90), "{steps:?}");

    std::fs::write(dir.path().join("bad.flac"), b"not sound").unwrap();
    let bad = loudness::measure(&tool, &dir.path().join("bad.flac"), |_| {});
    assert_eq!(bad.unwrap_err(), "unreadable");
    assert_eq!(
        loudness::find(&[dir.path().to_path_buf()], true).len(),
        2,
        "FLAC files are found, by their ending"
    );
}

#[test]
fn a_gain_goes_to_another_folder_and_the_file_stays_what_it_was() {
    let Some(tool) = tool() else { return };
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let file = sample(&tool, dir.path(), "a.flac", -24);
    let original = std::fs::read(&file).unwrap();
    let before = loudness::measure(&tool, &file, |_| {}).unwrap();
    let target = before.loudness.unwrap() + 5.0;
    let gains = loudness::plan(&[(file.as_path(), &before)], options(target, Peaks::Lower));
    let gain = gains[0].clone().unwrap();
    assert_eq!(gain.gain, 5.0);
    assert!(!gain.limiter);

    let mut steps = Vec::new();
    let done = loudness::apply(&tool, &file, &before, &gain, Some(&out), false, |n| {
        steps.push(n)
    })
    .unwrap();
    assert_eq!(done.outcome, Outcome::Written);
    assert_eq!(done.target, out.join("a.flac"));
    assert!(!steps.is_empty());
    assert_eq!(
        std::fs::read(&file).unwrap(),
        original,
        "the original stays"
    );

    let after = loudness::measure(&tool, &done.target, |_| {}).unwrap();
    assert!((after.loudness.unwrap() - gain.loudness).abs() <= 0.2);
    assert!((after.peak.unwrap() - gain.peak).abs() <= 0.2);
    assert_eq!(
        (
            after.codec.as_str(),
            after.sample_format.as_str(),
            after.channels.as_str()
        ),
        ("flac", "s32", "5.1")
    );
    assert!((after.seconds - before.seconds).abs() < 0.01);
    let tags = tags(&done.target);
    assert!(tags.iter().any(|(_, v)| v == "Noise"), "{tags:?}");
    assert!(
        !tags.iter().any(|(_, v)| v.contains("3.00 dB")),
        "the old ReplayGain value no longer fits: {tags:?}"
    );

    // A second run finds the name taken and leaves it alone.
    let again = loudness::apply(&tool, &file, &before, &gain, Some(&out), false, |_| {});
    assert_eq!(again.unwrap_err(), "target_exists");
    assert!(
        std::fs::read_dir(&out).unwrap().count() == 1,
        "no work file stays behind"
    );
}

#[test]
fn the_limiter_keeps_the_peaks_down() {
    let Some(tool) = tool() else { return };
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let file = sample(&tool, dir.path(), "a.flac", -6);
    let before = loudness::measure(&tool, &file, |_| {}).unwrap();
    // More than the peaks leave room for.
    let room = -1.0 - before.peak.unwrap();
    let target = before.loudness.unwrap() + room + 6.0;
    let lower = loudness::plan(&[(file.as_path(), &before)], options(target, Peaks::Lower));
    let lower = lower[0].clone().unwrap();
    assert!(lower.gain <= room && lower.gain > room - 0.2, "{lower:?}");
    assert!(lower.wanted > lower.gain);

    let limit = loudness::plan(&[(file.as_path(), &before)], options(target, Peaks::Limit));
    let limit = limit[0].clone().unwrap();
    assert!(limit.limiter);
    let done = loudness::apply(&tool, &file, &before, &limit, Some(&out), false, |_| {}).unwrap();
    let after = loudness::measure(&tool, &done.target, |_| {}).unwrap();
    // Between the samples a peak may stand a little above the limit.
    assert!(after.peak.unwrap() <= 0.0, "{after:?}");
    assert!(after.loudness.unwrap() > before.loudness.unwrap() + room);
    assert!((after.seconds - before.seconds).abs() < 0.01);
    assert_eq!(after.sample_format, "s32");
}

/// Written into another folder, copied unchanged and written anew in place:
/// the history takes each of them back.
#[test]
fn volume_changes_can_be_taken_back() {
    let Some(tool) = tool() else { return };
    let dir = tempfile::tempdir().unwrap();
    // History, settings and recycle bin of this test stay in its own folder.
    std::env::set_var("FILE_RENAMER_HOME", dir.path().join("home"));
    std::env::set_var("XDG_DATA_HOME", dir.path().join("data"));
    let work = dir.path().join("album");
    std::fs::create_dir(&work).unwrap();
    let quiet = sample(&tool, &work, "1.flac", -30);
    let loud = sample(&tool, &work, "2.flac", -20);
    let original = std::fs::read(&quiet).unwrap();
    let measured = [
        loudness::measure(&tool, &quiet, |_| {}).unwrap(),
        loudness::measure(&tool, &loud, |_| {}).unwrap(),
    ];
    let files = [
        (quiet.as_path(), &measured[0]),
        (loud.as_path(), &measured[1]),
    ];

    // 1. One album, one gain, into another folder.
    let album = loudness::together(&[&measured[0], &measured[1]]).unwrap();
    let gains = loudness::plan(&files, options(album + 4.0, Peaks::Lower));
    let (first, second) = (gains[0].clone().unwrap(), gains[1].clone().unwrap());
    assert_eq!(first.gain, second.gain);
    assert!((first.gain - 4.0).abs() < 0.11, "{first:?}");
    let out = dir.path().join("out");
    let done = loudness::apply(
        &tool,
        &quiet,
        &measured[0],
        &first,
        Some(&out),
        false,
        |_| {},
    )
    .unwrap();
    let run = history::note_loudness(None, done.change.unwrap()).unwrap();

    // 2. Same batch: a file that is already right is copied as it is.
    let same = loudness::plan(&files, options(album, Peaks::Lower));
    let same = same[1].clone().unwrap();
    assert!(!same.change);
    let done =
        loudness::apply(&tool, &loud, &measured[1], &same, Some(&out), false, |_| {}).unwrap();
    assert_eq!(done.outcome, Outcome::Copied);
    assert_eq!(
        std::fs::read(out.join("2.flac")).unwrap(),
        std::fs::read(&loud).unwrap()
    );
    let again = history::note_loudness(Some(&run), done.change.unwrap()).unwrap();
    assert_eq!(again, run, "one batch, one history entry");
    let entry = history::load().into_iter().find(|e| e.id == run).unwrap();
    assert_eq!(entry.action, history::Action::Loudness);
    assert_eq!(entry.changes.len(), 2);

    let report = history::undo(Some(&run)).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.restored, 2);
    assert!(!out.join("1.flac").exists() && !out.join("2.flac").exists());
    assert!(quiet.exists() && loud.exists());

    // 3. Nothing to change and no other folder: nothing is done.
    let done = loudness::apply(&tool, &loud, &measured[1], &same, None, false, |_| {}).unwrap();
    assert_eq!(done.outcome, Outcome::Unchanged);
    assert!(done.change.is_none());

    // 4. Written anew in place: the original comes back from the recycle bin.
    let done = loudness::apply(&tool, &quiet, &measured[0], &first, None, false, |_| {}).unwrap();
    assert_eq!(done.outcome, Outcome::Written);
    assert_eq!(done.target, quiet);
    assert_ne!(std::fs::read(&quiet).unwrap(), original);
    let now = loudness::measure(&tool, &quiet, |_| {}).unwrap();
    assert!((now.loudness.unwrap() - first.loudness).abs() <= 0.2);
    assert_eq!(std::fs::read_dir(&work).unwrap().count(), 2);
    let run = history::note_loudness(None, done.change.unwrap()).unwrap();
    let report = history::undo(Some(&run)).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(std::fs::read(&quiet).unwrap(), original);
}

#[test]
fn a_wav_file_keeps_its_bit_depth() {
    let Some(tool) = tool() else { return };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.wav");
    let status = Command::new(&tool.program)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
        ])
        .args(["anoisesrc=d=4:c=pink:a=0.2:seed=3", "-ac", "2"])
        .args(["-c:a", "pcm_s24le"])
        .arg(&file)
        .status()
        .unwrap();
    assert!(status.success());
    let before = loudness::measure(&tool, &file, |_| {}).unwrap();
    assert_eq!(before.codec, "pcm_s24le");
    let gains = loudness::plan(
        &[(file.as_path(), &before)],
        options(before.loudness.unwrap() - 6.0, Peaks::Lower),
    );
    let gain = gains[0].clone().unwrap();
    assert_eq!(gain.gain, -6.0);
    let out = dir.path().join("out");
    let done = loudness::apply(&tool, &file, &before, &gain, Some(&out), false, |_| {}).unwrap();
    let after = loudness::measure(&tool, &done.target, |_| {}).unwrap();
    assert_eq!(after.codec, "pcm_s24le");
    assert!((after.loudness.unwrap() - gain.loudness).abs() <= 0.2);
}

/// The sound as FFmpeg decodes it, as a checksum.
fn sound(tool: &Ffmpeg, path: &Path) -> String {
    let output = Command::new(&tool.program)
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-map", "0:a", "-f", "md5", "-"])
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn tags_leave_the_sound_alone() {
    let Some(tool) = tool() else { return };
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let file = sample(&tool, dir.path(), "a.flac", -24);
    let before = loudness::measure(&tool, &file, |_| {}).unwrap();
    let options = Options {
        method: Method::Tags,
        ..options(before.loudness.unwrap() + 3.2, Peaks::Lower)
    };
    let gain = loudness::plan(&[(file.as_path(), &before)], options)[0]
        .clone()
        .unwrap();
    let done = loudness::apply(&tool, &file, &before, &gain, Some(&out), false, |_| {}).unwrap();
    assert_eq!(done.outcome, Outcome::Written);
    assert_eq!(sound(&tool, &done.target), sound(&tool, &file));
    let tags = tags(&done.target);
    assert!(tags.iter().any(|(_, v)| v == "Noise"), "{tags:?}");
    assert_eq!(
        tags.iter().filter(|(_, v)| v == "+3.20 dB").count(),
        2,
        "for the album and for the file: {tags:?}"
    );
    assert!(!tags.iter().any(|(_, v)| v == "+3.00 dB"), "{tags:?}");
    let (old, new) = (file.metadata().unwrap(), done.target.metadata().unwrap());
    assert!(new.len().abs_diff(old.len()) < 200);
}

/// FFmpeg reports success for a file it could read only in part. The original
/// must then stay where it is.
#[test]
fn a_damaged_file_is_not_replaced_by_a_shorter_one() {
    let Some(tool) = tool() else { return };
    let dir = tempfile::tempdir().unwrap();
    let file = sample(&tool, dir.path(), "a.flac", -24);
    let whole = std::fs::read(&file).unwrap();
    let mut hole = whole.clone();
    let middle = hole.len() / 2;
    hole[middle..middle + 3000].fill(0);
    for damaged in [whole[..middle].to_vec(), hole] {
        std::fs::write(&file, &damaged).unwrap();
        let before = loudness::measure(&tool, &file, |_| {}).unwrap();
        let gains = loudness::plan(
            &[(file.as_path(), &before)],
            options(before.loudness.unwrap() + 3.0, Peaks::Lower),
        );
        let gain = gains[0].clone().unwrap();
        let done = loudness::apply(&tool, &file, &before, &gain, None, false, |_| {});
        assert_eq!(done.unwrap_err(), "damaged");
        assert_eq!(std::fs::read(&file).unwrap(), damaged);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
