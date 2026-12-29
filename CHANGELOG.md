# Changelog

What changed in each version of Renovo (called File Renamer up to 0.8). The
full notes, with a German translation, are on the
[release pages](https://github.com/PurpleProgrammer/Renovo/releases).
Versions follow [semantic versioning](https://semver.org/).

## 1.6.0 – unreleased

### New
- **Recognise episodes by their content.** Ripped discs often come out in the wrong order. “Recognise by content” in “Series” (`renovo identify`) tells which episode each MKV file holds, whatever its name says. It compares when the subtitles appear with subtitles from OpenSubtitles.com, so the picture subtitles of a Blu-ray need no text recognition. Uncertain files are held back until you choose their episode or accept the suggestion.
- **Files can swap names.** When episode 1 is to be called like episode 4 and the other way round, one run now renames both. Undo takes it back in one go.

### Fixed
- With “Replace existing files”, a file that is in the list itself and still waits for its new name is no longer replaced by another one of the list.

## 1.5.0 – 2026-12-28

### New
- **ReplayGain tags instead of new sound.** In “Loudness”, “ReplayGain tags only” (`renovo loudness --tags`) leaves the sound of FLAC files bit for bit as it is and notes the gain for your target in their tags. Players that support ReplayGain apply it; the files keep their size. All other tags and pictures stay untouched.

### Fixed
- **A damaged file is no longer replaced by a shorter one.** When parts of an original cannot be read, “Loudness” now says so and leaves it where it is.

## 1.4.0 – 2026-12-28

### New
- **Renovo remembers its window.** It opens where you last left it, in the same size, and maximized if it was. If that screen is no longer connected, the system chooses the place.

## 1.3.0 – 2026-12-27

### New
- **Loudness**: the new view “Loudness” (`renovo loudness`) makes FLAC and WAV files that are too quiet louder, or loud ones quieter, without touching their sound. Every channel of a file gets the same gain, so surround stays balanced; tags, cover and resolution stay. Set a target in LUFS or take it from files that sound right, per album (folder) or per file. When the peaks leave too little room, the gain stops before anything clips, or a limiter holds back the peaks. Needs FFmpeg; its folder can be entered in the settings.
- **Loudness changes can be undone.** Every batch is one entry in the history: copies in another folder are removed, a replaced original comes back from the recycle bin.
- **Keep the window in front.** The pin beside the version number, at the foot of the sidebar, keeps Renovo in front of all other windows, also while you work in another one. A second click lets it go. Renovo remembers the choice for the next start.

## 1.2.0 – 2026-12-24

### New
- **Keep or remove all tracks at once.** In “Tracks”, a checkbox above the list switches every track on or off, and shows how many are kept.

## 1.1.0 – 2026-12-22

### Changed
- **“Tracks” shows where the files go.** “Replace originals” or “To another folder” is now a visible choice, with the full path of the folder. Before, the target folder was hidden behind a line of text that did not look like a button.

### Fixed
- Cancelling the folder dialog in “Tracks” keeps the target folder instead of going back to replacing the originals.
- A copy that fails halfway, for example on a full drive, no longer stays in the target folder.

## 1.0.1 – 2026-12-22

### Fixed
- **Names with underscores are recognised.** Season, episode and year are now found when an underscore follows or precedes them, as in `Doctor Who 2005 s01e02_t05.mkv` or `Doctor_Who_s01e02_Title.mkv`.

## 1.0.0 – 2026-12-20

### New
- **Track changes can be undone.** Every batch in “Tracks” is one entry in the history. Undo sets flags, languages and names back, removes copies written to another folder, and brings a file that was written anew back from the recycle bin.
- **Replaced files come back.** Undoing a rename that replaced a file also restores that file from the recycle bin (Windows and Linux).
- **Crash reports.** After a crash the app shows a report on the next start, to copy or to open as a prefilled GitHub issue. Nothing is sent automatically. Settings → System → “Report a problem”.
- **Introduction at the first start**: interface language, TMDb and AcoustID keys, and whether MKVToolNix is found, each with a link. Every step can be skipped.

### Changed
- The command line tool is called `renovo`. `file-renamer` still works for now and says that the name changed.
- Project page with code signing policy and privacy statement; this changelog.

## 0.9.0 – 2026-12-20

### New
- **New name: Renovo**, “Give your files a new name.”, with a new icon. Settings, history and update path stay the same.
- **New look**: dark workspace, sidebar grouped into Rename, Tools and Manage, changes marked orange.
- **Update with one click** from the note at start.
- **Track presets by language** in “Tracks” (`presets`, `tracks --preset`).

## 0.8.0 – 2026-12-20

### New
- **Tracks**: reorder, remove and mark the audio and subtitle tracks of many MKV files at once (needs MKVToolNix).
- **Music by its sound**: files without tags are recognised through AcoustID.
- **Beta versions** can be offered as updates.

## 0.7.0 – 2026-12-07

### New
- **Subtitles** from OpenSubtitles.com, saved beside the video.
- **Episode lists** as CSV, JSON, Markdown or text.

## 0.6.1 – 2026-12-07

### New
- **Unpack archives**: ZIP, 7z and RAR, also in volumes and with a password; watched folders can unpack.

### Fixed
- The settings page scrolls again.

## 0.6.0 – 2026-12-07

### New
- **Updates from the settings**, checked by signature.
- **Episode picker** and **missing episodes** for series.
- Placeholders explain themselves; replacing on drives without a recycle bin is a setting.

## 0.5.1 – 2026-12-06

### New
- Keep running in the notification area; start with Windows.

### Changed
- Only one copy of the app runs at a time.

## 0.5.0 – 2026-12-06

### New
- **Watched folders** rename what arrives.
- **Media info in templates**: `{vf}`, `{resolution}`, `{vc}`, `{ac}`, `{channels}`, `{lang}`.

### Changed
- Replaced files go to the recycle bin.

## 0.4.0 – 2026-12-06

### New
- Explorer context menu entry (Windows), start in the last used view, “Confirm all”.

### Fixed
- Renames of an interrupted run reach the history; subtitles stay with their video.

## 0.3.0 – 2026-12-06

### New
- **Match picker** and uncertain matches that wait for confirmation.
- Series without `S01E02` in the name; series found by their other titles.

## 0.2.0 – 2026-12-06

### New
- **Portable version** for Windows; title, season and year from the folder name.

## 0.1.0 – 2026-12-05

First version: rename movies, series, music, photos and other files with templates and rules, preview, undo, checksums.
