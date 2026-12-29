//! Recognises the episodes of ripped discs, whose files are often out of
//! order: reads when the subtitles of each file appear, fetches a reference
//! subtitle for one episode after the other and compares them (see
//! [`crate::identify`]).

use crate::identify::{Comparison, Verdict, MIN_LINES};
use crate::parse;
use crate::provider::{Episode, Lookup, Source};
use crate::subtitle_times::{self, Times};
use crate::subtitles::{self, Account, EpisodeOf, Net, SeriesId, Session};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// The service allows only a few requests per second.
const PAUSE: Duration = Duration::from_millis(300);
/// For files that stay uncertain: how many other subtitles are tried per
/// episode, and how many downloads that may take in all.
const MORE_PER_EPISODE: usize = 2;
const MORE_DOWNLOADS: usize = 6;

type Stamp = (PathBuf, u64, Option<SystemTime>);

/// Times that were read, because going through a ripped file takes a while.
static READ: Mutex<Option<HashMap<Stamp, Vec<Times>>>> = Mutex::new(None);

/// When the subtitles of a file appear. Remembered until the file changes.
pub fn times(path: &Path) -> Result<Vec<Times>, String> {
    let meta = fs::metadata(path).map_err(|_| "unreadable".to_string())?;
    let key = (path.to_path_buf(), meta.len(), meta.modified().ok());
    if let Ok(read) = READ.lock() {
        if let Some(times) = read.as_ref().and_then(|map| map.get(&key)) {
            return Ok(times.clone());
        }
    }
    let times = subtitle_times::read(path)?;
    if let Ok(mut read) = READ.lock() {
        read.get_or_insert_with(HashMap::new)
            .insert(key, times.clone());
    }
    Ok(times)
}

/// A subtitle whose episode is known.
#[derive(Debug, Clone)]
pub struct Reference {
    pub season: u32,
    pub number: u32,
    pub title: String,
    pub starts: Vec<f64>,
}

/// What was found out about one file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recognised {
    pub path: PathBuf,
    pub verdict: Verdict,
    /// The episode it fits best, also when that is not sure.
    pub season: Option<u32>,
    pub number: Option<u32>,
    pub title: String,
    /// How well it fits, 0 to 1, and how well the next best does.
    pub score: f64,
    pub next: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Outcome {
    pub files: Vec<Recognised>,
    /// How many episodes there was a reference for.
    pub compared: usize,
    /// Why not all references could be had: a code as [`Net`] gives them.
    pub trouble: Option<String>,
    /// Downloads left today, where the service says so.
    pub remaining: Option<u64>,
}

/// What to recognise.
#[derive(Debug, Clone)]
pub struct Job {
    pub files: Vec<PathBuf>,
    /// The series at the source of the lookup.
    pub series: u64,
    /// Seasons to look in; empty: those in the file names. Of the specials
    /// (0) only those named there are looked at unless 0 is asked for.
    pub seasons: Vec<u32>,
    /// Language of the references. `None`: English if a file has English
    /// subtitles, because most references are, otherwise `fallback`.
    pub language: Option<String>,
    pub fallback: String,
    /// Where references are kept; the account allows few downloads a day.
    pub folder: PathBuf,
}

/// Compares files with references that are at hand.
pub fn compare(files: &[PathBuf], references: &[Reference]) -> Vec<Recognised> {
    let mut comparison = Comparison::new(files.iter().map(|f| starts_of(f)).collect());
    for reference in references {
        comparison.add(&reference.starts);
    }
    results(files, &comparison, references)
}

fn starts_of(file: &Path) -> Vec<Vec<f64>> {
    let times = times(file).unwrap_or_default();
    times.into_iter().map(|t| t.starts).collect()
}

fn results(
    files: &[PathBuf],
    comparison: &Comparison,
    references: &[Reference],
) -> Vec<Recognised> {
    files
        .iter()
        .zip(comparison.matches())
        .map(|(path, found)| {
            let best = found.episode.map(|e| &references[e]);
            Recognised {
                path: path.clone(),
                verdict: found.verdict,
                season: best.map(|b| b.season),
                number: best.map(|b| b.number),
                title: best.map(|b| b.title.clone()).unwrap_or_default(),
                score: found.fit.score,
                next: found.next,
            }
        })
        .collect()
}

/// Whether a track's language, `eng` or `en-GB`, is English.
fn is_english(language: &str) -> bool {
    let language = language.to_lowercase();
    matches!(language.split('-').next(), Some("en" | "eng"))
}

/// Fetches references until every file is recognised, and says what each one
/// is. `open` gives access to OpenSubtitles and is only called when something
/// has to be fetched. `progress` hears the episode that is next, how many were
/// compared, and how many there are at most; its `false` ends the search with
/// `cancelled`.
///
/// Fails with a code of the lookup, `no_season` when neither the job nor the
/// names say one, `no_times` when no file has enough subtitles, or, without
/// any reference, the reason for that (`no_references`).
pub fn recognise(
    lookup: &Lookup,
    net: &dyn Net,
    open: &mut dyn FnMut() -> Result<(Account, Session), String>,
    job: &Job,
    progress: &mut dyn FnMut(&Episode, usize, usize) -> bool,
) -> Result<Outcome, String> {
    let mut english = false;
    let mut starts = Vec::new();
    for file in &job.files {
        let times = times(file).unwrap_or_default();
        english |= times
            .iter()
            .any(|t| is_english(&t.language) && t.starts.len() >= MIN_LINES);
        starts.push(times.into_iter().map(|t| t.starts).collect::<Vec<_>>());
    }
    if starts.iter().flatten().all(|t| t.len() < MIN_LINES) {
        return Err("no_times".into());
    }
    let language = match &job.language {
        Some(language) => language.trim().to_lowercase(),
        None if english || job.fallback.is_empty() => "en".into(),
        None => job.fallback.clone(),
    };
    let episodes = candidates(lookup, job)?;
    let series = lookup.series(job.series).map_err(|e| e.to_string())?;
    let id = match lookup.source {
        Source::Tmdb => Some(SeriesId::Tmdb(job.series)),
        // Without the number the name has to do.
        Source::Tvmaze => lookup
            .imdb_id(job.series)
            .ok()
            .flatten()
            .map(SeriesId::Imdb),
    };
    let mut shelf = Shelf {
        folder: job
            .folder
            .join(format!("{:?}-{}", lookup.source, job.series).to_lowercase()),
        net,
        open,
        access: None,
        series: &series.name,
        id,
        language,
        trouble: None,
        remaining: None,
        fetched: 0,
    };

    let mut comparison = Comparison::new(starts);
    let mut references: Vec<Reference> = Vec::new();
    for (done, episode) in episodes.iter().enumerate() {
        if !progress(episode, done, episodes.len()) {
            return Err("cancelled".into());
        }
        if let Some(starts) = shelf.starts(episode, 0) {
            add(&mut comparison, &mut references, episode, starts);
        }
        if comparison.settled() {
            break;
        }
    }
    // What is still open may have been compared with a poor subtitle, or one
    // made for another episode: look at others for the episodes that are left.
    let first_round = shelf.fetched;
    'more: for rank in 1..=MORE_PER_EPISODE {
        for episode in left_over(&episodes, &comparison, &references) {
            if comparison.settled() || shelf.fetched >= first_round + MORE_DOWNLOADS {
                break 'more;
            }
            if !progress(episode, episodes.len() - 1, episodes.len()) {
                return Err("cancelled".into());
            }
            if let Some(starts) = shelf.starts(episode, rank) {
                add(&mut comparison, &mut references, episode, starts);
            }
        }
    }
    if references.is_empty() {
        return Err(shelf.trouble.unwrap_or_else(|| "no_references".into()));
    }
    Ok(Outcome {
        compared: references.len(),
        files: results(&job.files, &comparison, &references),
        trouble: shelf.trouble.filter(|_| !comparison.settled()),
        remaining: shelf.remaining,
    })
}

/// Takes the times of a reference in; a second one for the same episode
/// stands beside the first.
fn add(
    comparison: &mut Comparison,
    references: &mut Vec<Reference>,
    episode: &Episode,
    starts: Vec<f64>,
) {
    let same = |r: &Reference| (r.season, r.number) == (episode.season, episode.number);
    if let Some(number) = references.iter().position(same) {
        comparison.improve(number, &starts);
        return;
    }
    comparison.add(&starts);
    references.push(Reference {
        season: episode.season,
        number: episode.number,
        title: episode.title.clone(),
        starts,
    });
}

/// The episodes no file surely is, those next to recognised ones first,
/// because a disc holds episodes that follow each other.
fn left_over<'a>(
    episodes: &'a [Episode],
    comparison: &Comparison,
    references: &[Reference],
) -> Vec<&'a Episode> {
    let taken: Vec<(u32, u32)> = comparison
        .matches()
        .iter()
        .filter(|m| m.verdict == Verdict::Sure)
        .filter_map(|m| references.get(m.episode?))
        .map(|r| (r.season, r.number))
        .collect();
    let distance = |e: &Episode| {
        taken
            .iter()
            .filter(|(season, _)| *season == e.season)
            .map(|(_, number)| number.abs_diff(e.number))
            .min()
            .unwrap_or(u32::MAX)
    };
    let mut left: Vec<&Episode> = episodes
        .iter()
        .filter(|e| !taken.contains(&(e.season, e.number)))
        .collect();
    left.sort_by_key(|e| distance(e));
    left
}

/// The references that were kept, and the way to more of them.
struct Shelf<'a> {
    folder: PathBuf,
    net: &'a dyn Net,
    open: &'a mut dyn FnMut() -> Result<(Account, Session), String>,
    access: Option<(Account, Session)>,
    series: &'a str,
    id: Option<SeriesId>,
    language: String,
    /// Why nothing more can be fetched.
    trouble: Option<String>,
    remaining: Option<u64>,
    fetched: usize,
}

impl Shelf<'_> {
    /// When the lines of a subtitle for the episode appear; `rank` 0 is the
    /// best on offer. `None` if there is none that can be used.
    fn starts(&mut self, episode: &Episode, rank: usize) -> Option<Vec<f64>> {
        let more = match rank {
            0 => String::new(),
            n => format!(".{}", n + 1),
        };
        let path = self.folder.join(format!(
            "S{:02}E{:02}.{}{more}.srt",
            episode.season, episode.number, self.language
        ));
        let data = match fs::read(&path) {
            Ok(data) => data,
            // Without access or allowance the others fare no better, but
            // those that were kept can still be used.
            Err(_) if self.trouble.is_some() => return None,
            Err(_) => match self.fetch(episode, rank) {
                Ok(data) => {
                    let data = data?;
                    // If it cannot be kept, it still serves this once.
                    let _ = fs::create_dir_all(&self.folder).and_then(|()| fs::write(&path, &data));
                    data
                }
                Err(reason) => {
                    self.trouble = Some(reason);
                    return None;
                }
            },
        };
        Some(subtitle_times::of_srt(&data)).filter(|starts| starts.len() >= MIN_LINES)
    }

    fn fetch(&mut self, episode: &Episode, rank: usize) -> Result<Option<Vec<u8>>, String> {
        let (account, session) = match &mut self.access {
            Some(access) => access,
            None => self.access.insert((self.open)()?),
        };
        std::thread::sleep(PAUSE);
        let wanted = EpisodeOf {
            series: self.series,
            id: self.id,
            season: episode.season,
            number: episode.number,
        };
        let language = [self.language.clone()];
        let offers = subtitles::search_episode(self.net, account, session, &wanted, &language)?;
        let Some(offer) = offers.iter().filter(|offer| offer.fits).nth(rank) else {
            return Ok(None);
        };
        let (data, remaining) = subtitles::fetch(self.net, account, session, offer.file_id)?;
        self.fetched += 1;
        self.remaining = remaining.or(self.remaining);
        Ok(Some(data))
    }
}

/// The episodes the files may be. Those in the file names come first: often
/// they are at least the right ones, if in the wrong order.
fn candidates(lookup: &Lookup, job: &Job) -> Result<Vec<Episode>, String> {
    let named: Vec<(u32, Option<u32>)> = job
        .files
        .iter()
        .filter_map(|file| {
            let stem = file.file_stem()?.to_string_lossy();
            let name = parse::parse_series_name(&stem);
            Some((name.season?, name.episode))
        })
        .collect();
    let mut seasons: Vec<u32> = match job.seasons.is_empty() {
        true => named.iter().map(|(season, _)| *season).collect(),
        false => job.seasons.clone(),
    };
    seasons.sort_unstable();
    seasons.dedup();
    if seasons.is_empty() {
        return Err("no_season".into());
    }
    let is_named = |e: &Episode| named.contains(&(e.season, Some(e.number)));
    let mut episodes = lookup
        .episodes(job.series, &seasons)
        .map_err(|e| e.to_string())?;
    episodes.retain(|e| {
        seasons.contains(&e.season) && (e.season > 0 || job.seasons.contains(&0) || is_named(e))
    });
    episodes.sort_by_key(|e| (!is_named(e), e.season == 0, e.season, e.number));
    Ok(episodes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::testing::FakeHttp;
    use serde_json::{json, Value as Json};

    /// Lines at times only this episode has.
    fn lines(episode: u64) -> Vec<f64> {
        let mut time = episode as f64;
        (0..300u64)
            .map(|n| {
                time += 2.0 + ((n * n * 31 + n * 17 + 1) * (episode * 7 + 3) % 97) as f64 / 12.0;
                time
            })
            .collect()
    }

    fn srt(lines: &[f64]) -> Vec<u8> {
        let at = |t: f64| {
            let ms = (t * 1000.0).round() as u64;
            format!(
                "{:02}:{:02}:{:02},{:03}",
                ms / 3_600_000,
                ms / 60_000 % 60,
                ms / 1000 % 60,
                ms % 1000
            )
        };
        lines
            .iter()
            .map(|t| format!("1\n{} --> {}\nx\n\n", at(*t), at(t + 1.0)))
            .collect::<String>()
            .into_bytes()
    }

    /// Offers a subtitle for every episode and allows `allowance` downloads.
    struct Service {
        allowance: Mutex<u64>,
        asked: Mutex<Vec<String>>,
    }

    impl Net for Service {
        fn json(
            &self,
            _: bool,
            url: &str,
            _: &[(&str, &str)],
            body: Option<&Json>,
        ) -> Result<Json, String> {
            if let Some(body) = body {
                let mut left = self.allowance.lock().unwrap();
                *left = left.checked_sub(1).ok_or("subtitle_quota")?;
                let link = format!("https://dl.example/{}", body["file_id"]);
                return Ok(json!({ "link": link, "remaining": *left }));
            }
            self.asked.lock().unwrap().push(url.to_string());
            let episode: u64 = url
                .split("episode_number=")
                .nth(1)
                .and_then(|rest| rest.split('&').next()?.parse().ok())
                .unwrap();
            // The best offer for episode 4 was made for another one.
            let ids = if episode == 4 {
                vec![40, 4]
            } else {
                vec![episode]
            };
            let offer = |id: u64| {
                json!({ "attributes": {
                    "language": "en",
                    "download_count": id,
                    "files": [{ "file_id": id, "file_name": "x.srt" }]
                }})
            };
            Ok(json!({ "data": ids.into_iter().map(offer).collect::<Vec<_>>() }))
        }

        fn bytes(&self, url: &str) -> Result<Vec<u8>, String> {
            let episode = url.rsplit('/').next().unwrap().parse().unwrap();
            Ok(srt(&lines(episode)))
        }
    }

    /// Puts a file there and says when its subtitles appear.
    fn disc(dir: &Path, name: &str, starts: Vec<f64>) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, name).unwrap();
        let meta = fs::metadata(&path).unwrap();
        let key = (path.clone(), meta.len(), meta.modified().ok());
        let times = vec![Times {
            track: 3,
            language: "eng".into(),
            name: String::new(),
            starts,
        }];
        let mut read = READ.lock().unwrap();
        read.get_or_insert_with(HashMap::new).insert(key, times);
        path
    }

    fn found(outcome: &Outcome) -> Vec<(Verdict, Option<u32>)> {
        outcome
            .files
            .iter()
            .map(|f| (f.verdict, f.number))
            .collect()
    }

    #[test]
    fn a_disc_out_of_order_is_recognised_with_few_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let episodes: Vec<Json> = (1..=9)
            .map(|n| json!({ "season": 5, "number": n, "name": format!("Part {n}") }))
            .collect();
        let http = FakeHttp::new(vec![
            ("/shows/7/episodes", Json::Array(episodes)),
            (
                "/shows/7",
                json!({ "id": 7, "name": "Doctor Who", "externals": { "imdb": "tt0436992" } }),
            ),
        ]);
        let lookup = Lookup {
            http: &http,
            source: Source::Tvmaze,
            api_key: None,
            language: "en".into(),
        };
        let late = |episode| lines(episode).iter().map(|t| t + 4.0).collect();
        let mut job = Job {
            files: vec![
                disc(dir.path(), "Doctor Who s05e01.mkv", late(3)),
                disc(dir.path(), "Doctor Who s05e02.mkv", late(1)),
                disc(dir.path(), "Doctor Who s05e03.mkv", late(2)),
                disc(dir.path(), "Doctor Who s05e04.mkv", vec![1.0, 2.0]),
            ],
            series: 7,
            seasons: Vec::new(),
            language: None,
            fallback: "de".into(),
            folder: dir.path().join("references"),
        };
        let net = Service {
            allowance: Mutex::new(2),
            asked: Mutex::default(),
        };
        let account = || Ok((Account::default(), Session::default()));
        let run = |job: &Job| recognise(&lookup, &net, &mut { account }, job, &mut |_, _, _| true);

        // The allowance ends early: what was fetched is used and kept.
        let outcome = run(&job).unwrap();
        assert_eq!(outcome.trouble.as_deref(), Some("subtitle_quota"));
        assert_eq!((outcome.compared, outcome.remaining), (2, Some(0)));
        use Verdict::*;
        let files = found(&outcome);
        assert_eq!(files[0].0, Unsure);
        assert_eq!(files[1..3], [(Sure, Some(1)), (Sure, Some(2))]);
        assert_eq!(files[3], (NoTimes, None));
        assert!(net.asked.lock().unwrap()[0].contains("languages=en&parent_imdb_id=436992&"));

        // The next day only the missing one is fetched, and none beyond.
        *net.allowance.lock().unwrap() = 20;
        let outcome = run(&job).unwrap();
        assert_eq!((outcome.compared, outcome.trouble.clone()), (3, None));
        assert_eq!(outcome.remaining, Some(19));
        assert_eq!(found(&outcome)[0], (Sure, Some(3)));
        assert_eq!(outcome.files[0].title, "Part 3");

        // A wrong subtitle for episode 4: the next one on offer is tried.
        let all = std::mem::take(&mut job.files);
        job.files = vec![
            all[1].clone(),
            all[2].clone(),
            all[0].clone(),
            disc(dir.path(), "Doctor Who s05e05.mkv", late(4)),
        ];
        let outcome = run(&job).unwrap();
        assert_eq!(found(&outcome)[3], (Sure, Some(4)));
        assert!(job.folder.join("tvmaze-7/S05E04.en.2.srt").exists());
        job.files = all;

        let stop = recognise(&lookup, &net, &mut { account }, &job, &mut |_, _, _| false);
        assert_eq!(stop.unwrap_err(), "cancelled");
        job.files.drain(..3);
        assert_eq!(run(&job).unwrap_err(), "no_times");
        job.files = vec![disc(dir.path(), "title_t00.mkv", late(1))];
        assert_eq!(run(&job).unwrap_err(), "no_season");
        job.seasons = vec![5];
        assert_eq!(found(&run(&job).unwrap()), [(Sure, Some(1))]);
    }
}
