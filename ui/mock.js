// Sample data for trying the interface in a browser, without the desktop app.
// The app itself never loads this file.
'use strict';

(() => {
  const params = new URLSearchParams(location.search);
  const dir = '/Videos/Eingang';
  const samples = {
    movie: [
      ['dune.part.two.2024.2160p.web-dl.x265.mkv', 'Dune: Part Two (2024)', 'Dune - Part Two (2024).mkv'],
      ['dune.part.two.2024.2160p.web-dl.x265.de.srt', 'Dune: Part Two (2024)', 'Dune - Part Two (2024).de.srt'],
      ['Das.Boot.1981.Directors.Cut.German.1080p.BluRay.mkv', 'Das Boot (1981)', 'Das Boot (1981).mkv'],
      ['the_grand_budapest_hotel_(2014)_720p.mp4', 'Grand Budapest Hotel (2014)', 'Grand Budapest Hotel (2014).mp4'],
      ['Heidi (2015).mkv', 'Heidi (2015)', 'Heidi (2015).mkv'],
      ['Dune.mkv', 'Dune (2021)', 'Dune (2021).mkv'],
      ['Dune.de.srt', 'Dune (2021)', 'Dune (2021).de.srt'],
      ['urlaub-video-final2.mov', '', null, 'no_match'],
      ['Parasite.2019.KOREAN.1080p.mkv', 'Parasite (2019)', 'Parasite (2019).mkv'],
      ['parasite 2019 remux.mkv', 'Parasite (2019)', 'Parasite (2019).mkv'],
    ],
    series: [
      ['Dark.S01E01.German.1080p.WEB.mkv', 'Dark S01E01', 'Dark/Staffel 01/Dark - S01E01 - Geheimnisse.mkv'],
      ['Dark.S01E02.German.1080p.WEB.mkv', 'Dark S01E02', 'Dark/Staffel 01/Dark - S01E02 - Lügen.mkv'],
      ['Dark.S01E03.German.1080p.WEB.mkv', 'Dark S01E03', 'Dark/Staffel 01/Dark - S01E03 - Gestern und Heute.mkv'],
      ['dark 1x04.mkv', 'Dark S01E04', 'Dark/Staffel 01/Dark - S01E04 - Doppelleben.mkv'],
      ['Dark.Trailer.mkv', '', null, 'no_episode_number'],
    ],
    music: [
      ['01 - track.mp3', 'tags', 'Züri West/Hoover Jam/01 I schänke dr mis Härz.mp3'],
      ['02 - track.mp3', 'tags', 'Züri West/Hoover Jam/02 Fingt ds Glück eim.mp3'],
      ['aufnahme.flac', '', null, 'no_tags'],
    ],
    photo: [
      ['IMG_4411.jpg', 'exif', '2024/2024-07-14 09.30.05 X100V.jpg'],
      ['IMG_4412.jpg', 'exif', '2024/2024-07-14 09.31.48 X100V.jpg'],
      ['scan.png', 'file', '2023/2023-02-01 18.02.11.png'],
    ],
    general: [
      ['scan_001.pdf', '', 'Beleg 001.pdf'],
      ['scan_002.pdf', '', 'Beleg 002.pdf'],
      ['scan_003.pdf', '', 'Beleg 003.pdf'],
    ],
  };

  const settings = {
    tmdb_key: 'demo',
    language: 'de',
    ui_language: params.get('lang') || '',
    welcomed: !params.has('welcome'),
    series_source: 'tmdb',
    action: 'move',
    on_conflict: 'skip',
    templates: { series: '{n}/Staffel {s:02}/{n} - {S00E00} - {t}' },
    track_presets: params.has('nopresets') ? [] : [
      {
        name: 'Deutsch zuerst',
        audio: [{ language: 'de', contains: '', default: true, forced: false, drop: false }, { language: 'en', contains: '', default: false, forced: false, drop: false }, { language: '', contains: 'Kommentar', default: false, forced: false, drop: true }],
        subtitles: [{ language: 'de', contains: 'Forced', default: false, forced: true, drop: false }, { language: 'de', contains: '', default: false, forced: false, drop: false }],
        other_audio: 'keep',
        other_subtitles: 'drop',
      },
    ],
    watches: [
      { folder: 'D:\\Downloads\\Filme', mode: 'movie', output: 'E:\\Mediathek\\Filme', action: 'hardlink', enabled: true },
      { folder: 'D:\\Downloads\\Serien', mode: 'series', output: null, action: 'move', enabled: true },
    ],
  };
  // Two albums in 5.1 that are too quiet: [name, loudness, peak, seconds].
  const music = '/Musik/FLAC';
  const quiet = {
    [`${music}/Nordlicht (5.1)`]: [
      ['01 Aufbruch.flac', -20.0, -6.7, 148], ['02 Küstenlinie.flac', -21.8, -4.4, 163], ['03 Heimweh.flac', -21.0, -9.0, 195],
      ['04 Sturmnacht.flac', -21.8, -6.5, 181], ['05 Leuchtfeuer.flac', -20.4, -7.4, 144], ['06 Stille.flac', null, null, 12],
      ['07 Rückweg.flac', -20.2, -3.5, 228],
    ],
    [`${music}/Kammerton (5.1)`]: [['01 Auftakt.flac', -27.4, -14.1, 201], ['02 Fuge.flac', -29.0, -15.8, 254], ['03 Ausklang.flac', -25.9, -12.6, 176]],
  };
  const measuredAs = (path) => {
    const folder = path.slice(0, path.lastIndexOf('/'));
    const [, loudness, peak, seconds] = (quiet[folder] || []).find((f) => path.endsWith(f[0])) || [null, -16.2, -1.4, 200];
    return { loudness, peak, seconds, codec: 'flac', sample_format: 's32', channels: path.includes('5.1') ? '5.1' : 'stereo' };
  };
  const together = (list) => {
    const heard = list.filter((m) => m.loudness !== null);
    const time = heard.reduce((n, m) => n + m.seconds, 0);
    return time ? Math.round(100 * Math.log10(heard.reduce((n, m) => n + m.seconds * 10 ** (m.loudness / 10), 0) / time)) / 10 : null;
  };
  const round = (n) => Math.round(n * 10) / 10;

  const history = [
    {
      id: '20261226-183000-410',
      time: '2026-12-26 18:30:00',
      action: 'loudness',
      undone: false,
      changes: [
        { from: `${music}/Live 1994/01 Intro.flac`, to: `${music}/Live 1994/01 Intro.flac`, replaced: true },
        { from: `${music}/Live 1994/02 Hafen.flac`, to: `${music}/Live 1994/02 Hafen.flac`, replaced: true },
      ],
    },
    {
      id: '20261219-211000-300',
      time: '2026-12-19 21:10:00',
      action: 'tracks',
      undone: false,
      changes: [
        { from: `${dir}/Dark S01E01.mkv`, to: `${dir}/Dark S01E01.mkv`, tracks: [] },
        { from: `${dir}/Dark S01E02.mkv`, to: `${dir}/Dark S01E02.mkv`, replaced: true, tracks: [] },
      ],
    },
    {
      id: '20261204-201500-120',
      time: '2026-12-04 20:15:00',
      action: 'move',
      undone: false,
      changes: [
        { from: `${dir}/dark 1x04.mkv`, to: `${dir}/Dark/Staffel 01/Dark - S01E04 - Doppelleben.mkv` },
        { from: `${dir}/dark 1x05.mkv`, to: `${dir}/Dark/Staffel 01/Dark - S01E05 - Wahrheiten.mkv` },
      ],
    },
    { id: '20261201-091200-004', time: '2026-12-01 09:12:00', action: 'copy', undone: true, changes: [{ from: `${dir}/a.jpg`, to: `${dir}/2024/a.jpg` }] },
  ];

  // "Dune" without a year: several films fit, so the match waits for a choice.
  const dunes = [
    { id: 438631, title: 'Dune', year: 2021, other: '', note: '' },
    { id: 841, title: 'Der Wüstenplanet', year: 1984, other: 'Dune', note: '' },
    { id: 693134, title: 'Dune: Part Two', year: 2024, other: '', note: '' },
  ];
  const online = (mode) => mode === 'movie' || mode === 'series';
  const keyOf = (row) => (row[0].startsWith('Dune.') ? 'dune' : row[1].replace(/ S\d+E\d+$/, '').toLowerCase() || row[0].toLowerCase());

  // Season 1 of "Dark" and the start of season 2, for the episode list.
  const darkTitles = ['Geheimnisse', 'Lügen', 'Gestern und Heute', 'Doppelleben', 'Wahrheiten', 'Sic Mundus Creatus Est', 'Kreuzwege', 'Was man sät, das wird man ernten', 'Alles ist jetzt', 'Alpha und Omega'];
  const darkEpisodes = [
    { season: 0, number: 1, title: 'Making of', airdate: '2018-01-01' },
    ...darkTitles.map((title, i) => ({ season: 1, number: i + 1, title, airdate: '2017-12-01' })),
    { season: 2, number: 1, title: 'Anfänge und Enden', airdate: '2019-06-21' },
    { season: 2, number: 2, title: 'Dunkle Materie', airdate: '2019-06-21' },
  ];
  const two = (n) => String(n).padStart(2, '0');

  const preview = ({ mode, files, picks = {}, episodes = {}, held = [] }) => {
    const seen = new Map();
    const groups = new Map();
    const items = files.map((source) => {
      let row = samples[mode].find((s) => `${dir}/${s[0]}` === source) || [source, '', null, 'no_match'];
      const byHand = mode === 'series' && episodes[source];
      const assigned = byHand && darkEpisodes.find((e) => e.season === byHand.season && e.number === byHand.number);
      if (held.includes(source) && !assigned) row = [row[0], '', null, 'held'];
      if (assigned) {
        const code = `S${two(assigned.season)}E${two(assigned.number)}`;
        row = [row[0], `Dark ${code}`, `Dark/Staffel ${two(assigned.season)}/Dark - ${code} - ${assigned.title}.mkv`];
      }
      const group = online(mode) ? keyOf(row) : '';
      const pick = picks[group];
      if (group && !groups.has(group)) {
        const dune = group === 'dune';
        const title = pick?.query || (dune ? 'Dune' : row[1].replace(/ (S\d+E\d+|\(\d+\))$/, ''));
        const year = Number(/\((\d+)\)$/.exec(row[1])?.[1]) || null;
        const choices = dune ? dunes : row[2] ? [{ id: 1, title, year, other: '', note: '' }] : [];
        groups.set(group, { key: group, title, choices, chosen: pick?.id || choices[0]?.id || null, unsure: dune && !pick?.id });
      }
      if (!row[2]) return { source, target: null, status: 'no_match', detail: row[3], matched: row[1], group: mode === 'series' ? 'dark' : group };
      const found = groups.get(group);
      const chosen = found?.choices.find((c) => c.id === found.chosen);
      const name = chosen && group === 'dune' ? row[2].replace('Dune (2021)', `${chosen.title.replace(':', ' -')} (${chosen.year})`) : row[2];
      const target = `${dir}/${name}`;
      let status = target === source ? 'unchanged' : found?.unsure ? 'unsure' : 'ok';
      let detail = status === 'unsure' ? 'unsure' : '';
      if (seen.has(target)) {
        status = 'conflict';
        detail = 'duplicate_target';
        seen.get(target).status = 'conflict';
        seen.get(target).detail = 'duplicate_target';
      }
      const item = { source, target, status, detail, matched: row[1], group };
      const code = mode === 'series' && /S(\d+)E(\d+)$/.exec(row[1]);
      if (code) item.episode = { series: 1, season: Number(code[1]), number: Number(code[2]), last: Number(code[2]) };
      seen.set(target, item);
      return item;
    });
    for (const group of groups.values()) {
      const have = items.filter((i) => i.group === group.key && i.episode).map((i) => i.episode);
      if (mode !== 'series' || !have.length) continue;
      group.missing = darkEpisodes.filter((e) => have.some((h) => h.season === e.season) && !have.some((h) => h.season === e.season && h.number === e.number));
    }
    return { items, groups: [...groups.values()] };
  };

  const commands = {
    settings_get: () => structuredClone(settings),
    window_pin: () => null,
    settings_set: (a) => Object.assign(settings, a.settings),
    app_info: () => ({ version: '0.9.0', home: 'C:\\Users\\Du\\AppData\\Roaming\\File Renamer' }),
    startup_paths: () => [],
    context_menu_get: () => false,
    context_menu_set: () => null,
    tray_labels: () => null,
    autostart_get: () => false,
    autostart_set: () => null,
    episodes: () => structuredClone(darkEpisodes),
    episodes_export: () => null,
    // Files in another order than their names say, one uncertain and one without subtitles.
    identify_read: () => new Promise((resolve) => setTimeout(() => resolve(600), 150)),
    identify_stop: () => null,
    identify_match: (a) => ({
      files: a.files.map((path, i, all) => {
        const verdict = i === all.length - 1 && i > 2 ? 'no_times' : i === all.length - 2 && i > 2 ? 'unsure' : 'sure';
        const number = ((i + 1) % 4) + 1;
        const known = verdict !== 'no_times';
        return { path, verdict, season: known ? 1 : null, number: known ? number : null, title: known ? darkTitles[number - 1] : '', score: verdict === 'sure' ? 0.74 - i * 0.06 : 0.17, next: 0.08 };
      }),
      compared: 6,
      trouble: params.has('quota') ? 'subtitle_quota' : null,
      remaining: params.has('quota') ? 0 : 13,
    }),
    subtitles_find: () => [`${dir}/Dark.S01E05.mkv`, `${dir}/Heat (1995).mkv`, `${dir}/Urlaub 2019.mp4`],
    subtitle_search: (a) =>
      new Promise((resolve) =>
        setTimeout(() => {
          if (a.path.includes('Urlaub')) return resolve([]);
          const offer = (file_id, language, release, downloads, more) => ({ file_id, language, release, downloads, hearing_impaired: false, trusted: true, exact: false, machine: false, title: 'Dark (2017)', fits: true, ...more });
          resolve([offer(1, 'de', 'Dark.S01E05.German.1080p.WEB', 4211, { exact: true }), offer(2, 'de', 'Dark.S01E05.720p.NF', 310, { hearing_impaired: true }), offer(3, 'en', 'Dark.S01E05.WEBRip', 15020)]);
        }, 120),
      ),
    subtitle_download: (a) => new Promise((resolve) => setTimeout(() => resolve({ path: `${a.path.slice(0, a.path.lastIndexOf('.'))}.${a.found.language}.srt`, remaining: 17 }), 120)),
    tracks_tools: () => (params.has('nomkv') ? null : ['C:\\Program Files\\MKVToolNix', "mkvmerge v82.0 ('I'm The President') 64-bit"]),
    tracks_find: () => [1, 2, 3, 4, 5, 6].map((n) => `${dir}/Dark.S02E0${n}.mkv`),
    tracks_read: (a) => {
      const t = (id, kind, codec, language, more) => ({ id, number: id + 1, kind, codec, language, name: '', default: false, forced: false, channels: 0, ...more });
      const list = [
        t(0, 'video', 'HEVC/H.265/MPEG-H', 'und'),
        t(1, 'audio', 'E-AC-3', 'en', { channels: 6, default: true, name: 'English 5.1' }),
        t(2, 'audio', 'E-AC-3', 'de', { channels: 6, name: 'Deutsch 5.1' }),
        t(3, 'subtitles', 'SubRip/SRT', 'en', { default: true }),
        t(4, 'subtitles', 'SubRip/SRT', 'de', { forced: true, name: 'Forced' }),
        t(5, 'subtitles', 'SubRip/SRT', 'de'),
      ];
      if (a.path.endsWith('6.mkv')) list.pop();
      if (a.path.endsWith('3.mkv')) list.splice(3, 0, t(6, 'audio', 'AC-3', 'de', { channels: 2, name: 'Kommentar' }));
      if (a.path.endsWith('5.mkv')) list.splice(2, 1);
      return list;
    },
    tracks_apply: (a) => new Promise((resolve) => setTimeout(() => resolve({ outcome: 'remuxed', run: 'mock-run' }), 400)),
    tracks_apply_preset: (a) => new Promise((resolve) => setTimeout(() => resolve({ outcome: 'remuxed', run: 'mock-run' }), 400)),
    // A rough copy of the core's arrangement, enough to look at.
    tracks_plan: (a) => {
      const { tracks, preset } = a;
      const missing = [];
      const layout = [];
      for (const kind of ['video', 'audio', 'subtitles']) {
        const rules = kind === 'video' ? [] : preset[kind];
        const others = kind === 'audio' ? preset.other_audio : preset.other_subtitles;
        const fits = (r, x) => (!r.language || x.language.startsWith(r.language)) && (!r.contains || x.name.toLowerCase().includes(r.contains.toLowerCase()));
        const of = tracks.filter((x) => x.kind === kind).map((x) => {
          const cands = rules.map((r, i) => [r, i]).filter(([r]) => fits(r, x)).sort(([a, i], [b, j]) => (!a.contains - !b.contains) || i - j);
          return { x, pick: cands.length ? cands[0][1] : null };
        });
        rules.forEach((r, i) => { if (!r.drop && !of.some((o) => o.pick === i)) missing.push({ kind, rule: (r.language || '*') + (r.contains ? `~${r.contains}` : '') }); });
        of.sort((a, b) => (a.pick ?? 99) - (b.pick ?? 99));
        const def = of.find((o) => o.pick != null && rules[o.pick].default && !rules[o.pick].drop);
        for (const o of of) {
          const r = o.pick != null ? rules[o.pick] : null;
          const keep = r ? !r.drop : others === 'keep';
          layout.push({ id: o.x.id, keep, default: def ? o === def : o.x.default, forced: o.x.forced || !!(r && r.forced), language: o.x.language, name: o.x.name });
        }
      }
      const remux = layout.some((w, i) => !w.keep || w.id !== tracks[i].id);
      const changes = remux || layout.some((w) => { const x = tracks.find((y) => y.id === w.id); return x.default !== w.default || x.forced !== w.forced; });
      return { layout, missing, changes, remux };
    },
    tracks_preset_from: (a) => ({ name: a.name, audio: [{ language: 'de', contains: '', default: true, forced: false, drop: false }, { language: 'en', contains: '', default: false, forced: false, drop: false }], subtitles: [{ language: 'de', contains: 'Forced', default: false, forced: true, drop: false }, { language: 'de', contains: '', default: false, forced: false, drop: false }], other_audio: 'keep', other_subtitles: 'drop' }),
    loudness_tool: () => (params.has('noffmpeg') ? null : ['C:\\Users\\Du\\AppData\\Local\\Microsoft\\WinGet\\Links\\ffmpeg.exe', 'ffmpeg version 8.0']),
    loudness_find: (a) => (a.paths[0] === 'demo' ? Object.entries(quiet).flatMap(([folder, files]) => files.map((f) => `${folder}/${f[0]}`)) : a.paths),
    loudness_measure: (a) => new Promise((resolve) => setTimeout(() => resolve(measuredAs(a.path)), 120)),
    loudness_together: (a) => together(a.measured),
    // A rough copy of the core's plan, enough to look at.
    loudness_plan: (a) => {
      const { target, scope, ceiling, method } = a.options;
      const tags = method === 'tags';
      const peaks = tags ? 'lower' : a.options.peaks;
      const key = (f, i) => (scope === 'album' ? f.path.slice(0, f.path.lastIndexOf('/')) : i);
      return a.files.map((file, i) => {
        const group = a.files.filter((f, j) => key(f, j) === key(file, i)).map((f) => f.measured);
        const loudness = together(group);
        if (loudness === null) return null;
        const wanted = round(target - loudness);
        const room = ceiling - Math.max(...group.map((m) => m.peak ?? -Infinity));
        const limiter = peaks === 'limit' && wanted > 0 && wanted > room;
        let gain = peaks === 'lower' && wanted > 0 ? Math.max(0, Math.floor(Math.min(wanted, room) * 10 + 1e-9) / 10) : wanted;
        const change = tags || Math.abs(gain) >= 0.1;
        if (!change) gain = 0;
        const own = file.measured;
        const peak = own.peak === null ? -99 : own.peak + gain;
        return { gain, wanted, limiter: limiter && change, loudness: round((own.loudness ?? -70) + gain), peak: round(limiter ? Math.min(peak, ceiling) : peak), ceiling, change, ...(tags && { tags: { track_gain: gain, track_peak: own.peak, album_gain: gain, album_peak: own.peak } }) };
      });
    },
    loudness_apply: (a) =>
      new Promise((resolve, reject) =>
        setTimeout(() => {
          if (a.path.endsWith('Fuge.flac') && a.output) return reject('target_exists');
          resolve({ outcome: a.gain.change ? 'written' : 'copied', target: a.output ? `${a.output}/${a.path.split('/').pop()}` : a.path, run: 'mock-loudness' });
        }, 300),
      ),
    archives_find: () => [`${dir}/Dark.S01E05.part1.rar`, `${dir}/Musik.zip`, `${dir}/Geheim.7z`],
    archive_extract: (a) =>
      new Promise((resolve, reject) =>
        setTimeout(() => {
          if (a.path.endsWith('.7z') && !a.password) return reject('needs_password');
          const many = a.path.endsWith('.zip');
          const folder = many ? `${a.output || dir}/Musik` : a.output || dir;
          const files = many ? [`${folder}/01 - track.mp3`, `${folder}/02 - track.mp3`] : [`${folder}/Dark.S01E05.mkv`];
          resolve([{ archive: a.path, folder, files, skipped: many ? [{ path: 'cover.jpg', reason: 'target_exists' }] : [] }, a.remove && !many]);
        }, 150),
      ),
    update_check: () => ({ current: '0.9.0', version: params.get('update') === 'none' ? null : params.get('update') === 'beta' ? '0.10.0-beta.1' : '0.10.0', notes: '', manual: params.get('update') === 'manual', beta: params.get('update') === 'beta' }),
    update_install: () => new Promise(() => {}),
    open_releases: () => null,
    watch_status: () => (settings.watches || []).map((w, i) => ({
      folder: w.folder,
      done: [],
      history_id: null,
      waiting: i === 0 ? [{ path: `${w.folder}/dune.mkv`, reason: 'unsure' }, { path: `${w.folder}/clip.mkv`, reason: 'no_match' }] : [],
      arriving: i === 1 ? 1 : 0,
      error: '',
    })),
    expand: (a) => (a.paths[0] === 'demo' ? samples[a.mode].map((s) => `${dir}/${s[0]}`) : a.paths),
    preview: (a) => preview(a.request),
    apply: (a) => ({
      action: a.action,
      done: a.items.filter((i) => i.status === 'ok').map((i) => ({ from: i.source, to: i.target })),
      skipped: [],
      failed: [],
      history_id: a.action === 'test' ? null : 'demo',
    }),
    history_list: () => history,
    history_undo: (a) => ({ id: a.id, restored: 2, failed: [] }),
    crash_pending: () => (params.has('crash') ? {
      id: 'crash-20261220-153012-123.txt',
      text: "Renovo app 1.0.0-beta.1\nSystem: windows x86_64\nTime: 2026-12-20 15:30:12\n\nPanic in thread 'main' at src-tauri/src/main.rs:241:\ncalled `Option::unwrap()` on a `None` value\n\nLast errors of the interface:\n2026-12-20 15:29:58 TypeError: row.plan is undefined (app.js:1081)\n",
    } : null),
    crash_seen: () => null,
    crash_send: () => null,
    crash_about: () => 'Renovo app 1.0.0-beta.1\nSystem: windows x86_64\nMKVToolNix: mkvmerge v88.0 64-bit\n',
    ui_error: () => null,
    open_link: () => null,
    checksum_compute: (a) => a.files.map((path, i) => ({ path, hash: (0x9e3779b9 * (i + 7)).toString(16).padStart(8, '0').repeat(a.algo === 'sfv' ? 1 : 8).slice(0, a.algo === 'sfv' ? 8 : 64), error: '' })),
    checksum_create: () => [],
    checksum_verify: () => samples.movie.slice(0, 4).map((s, i) => ({ path: `${dir}/${s[0]}`, expected: '', actual: '', verdict: i === 2 ? 'mismatch' : 'ok' })),
  };

  window.MOCK = {
    invoke: async (name, args) => {
      await new Promise((r) => setTimeout(r, 60));
      return commands[name](args || {});
    },
    dialog: { open: async () => ['demo'], save: async () => `${dir}/checksums.sha256` },
    autoload: params.has('empty') ? null : ['demo'],
  };
})();
