//! Changes single tags of a FLAC file and nothing else: the sound, the
//! pictures and all other tags are carried over byte for byte. The result is
//! a new file; the one that was read stays as it is.

use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::Path;

const STREAMINFO: u8 = 0;
const VORBIS_COMMENT: u8 = 4;
/// Written as the maker of a tag block where a file has none yet.
const VENDOR: &str = "Renovo";

/// Copies the FLAC file `input` to `output`, without the tags named in
/// `remove` (in any spelling) and with those in `add` at the end.
/// `progress` hears the percentage.
///
/// Fails with `unreadable` when `input` is no FLAC file.
pub fn write(
    input: &Path,
    output: &Path,
    remove: &[&str],
    add: &[(&str, String)],
    mut progress: impl FnMut(u8),
) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let file = File::open(input).map_err(io)?;
    let size = file.metadata().map_err(io)?.len();
    let mut reader = BufReader::new(file);
    let (before, mut blocks) = read_blocks(&mut reader)?;

    match blocks.iter().position(|(kind, _)| *kind == VORBIS_COMMENT) {
        Some(at) => blocks[at].1 = edit(&blocks[at].1, remove, add).ok_or("unreadable")?,
        None => {
            let mut empty = Vec::new();
            push_text(&mut empty, VENDOR.as_bytes());
            empty.extend(0u32.to_le_bytes());
            let tags = edit(&empty, remove, add).ok_or("unreadable")?;
            // The stream information always comes first.
            blocks.insert(1, (VORBIS_COMMENT, tags));
        }
    }

    let mut out = File::create(output).map_err(io)?;
    out.write_all(&before).map_err(io)?;
    let last = blocks.len() - 1;
    for (index, (kind, data)) in blocks.iter().enumerate() {
        // A block says in three bytes how long it is.
        if data.len() >= 1 << 24 {
            return Err("tags_too_long".into());
        }
        let first = if index == last { kind | 0x80 } else { *kind };
        let length = (data.len() as u32).to_be_bytes();
        out.write_all(&[first, length[1], length[2], length[3]])
            .map_err(io)?;
        out.write_all(data).map_err(io)?;
    }
    let mut buffer = vec![0; 1 << 20];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buffer).map_err(io)?;
        if n == 0 {
            break;
        }
        out.write_all(&buffer[..n]).map_err(io)?;
        done += n as u64;
        progress((done * 100 / size.max(1)).min(100) as u8);
    }
    out.sync_all().map_err(io)?;
    progress(100);
    Ok(())
}

type Block = (u8, Vec<u8>);

/// Everything up to the sound: what stands before the first block, and the
/// blocks with their kind.
fn read_blocks(reader: &mut impl Read) -> Result<(Vec<u8>, Vec<Block>), String> {
    let bad = |_| "unreadable".to_string();
    let mut before = vec![0; 4];
    reader.read_exact(&mut before).map_err(bad)?;
    // Some programs put an ID3 tag in front, which FLAC does not provide for.
    if before.starts_with(b"ID3") {
        let mut rest = [0; 6];
        reader.read_exact(&mut rest).map_err(bad)?;
        let length = rest[2..]
            .iter()
            .fold(0usize, |n, b| n << 7 | usize::from(b & 0x7f));
        before.extend(rest);
        let start = before.len();
        before.resize(start + length + 4, 0);
        reader.read_exact(&mut before[start..]).map_err(bad)?;
    }
    if !before.ends_with(b"fLaC") {
        return Err("unreadable".into());
    }
    let mut blocks = Vec::new();
    loop {
        let mut head = [0; 4];
        reader.read_exact(&mut head).map_err(bad)?;
        let length = u32::from_be_bytes([0, head[1], head[2], head[3]]) as usize;
        let mut data = vec![0; length];
        reader.read_exact(&mut data).map_err(bad)?;
        blocks.push((head[0] & 0x7f, data));
        if head[0] & 0x80 != 0 {
            break;
        }
    }
    if blocks[0].0 != STREAMINFO {
        return Err("unreadable".into());
    }
    Ok((before, blocks))
}

fn push_text(out: &mut Vec<u8>, text: &[u8]) {
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text);
}

/// A tag block with some tags taken out and others added. `None` when it is
/// not built as it should be.
fn edit(block: &[u8], remove: &[&str], add: &[(&str, String)]) -> Option<Vec<u8>> {
    let mut rest = block;
    let vendor = take_text(&mut rest)?;
    let count = take_number(&mut rest)?;
    let mut kept: Vec<&[u8]> = Vec::new();
    for _ in 0..count {
        let tag = take_text(&mut rest)?;
        let key = tag.split(|&b| b == b'=').next().unwrap_or(tag);
        if !remove
            .iter()
            .any(|r| key.eq_ignore_ascii_case(r.as_bytes()))
        {
            kept.push(tag);
        }
    }
    let mut out = Vec::with_capacity(block.len() + 256);
    push_text(&mut out, vendor);
    out.extend(((kept.len() + add.len()) as u32).to_le_bytes());
    for tag in kept {
        push_text(&mut out, tag);
    }
    for (key, value) in add {
        push_text(&mut out, format!("{key}={value}").as_bytes());
    }
    Some(out)
}

fn take_number(rest: &mut &[u8]) -> Option<usize> {
    let (number, after) = rest.split_first_chunk::<4>()?;
    *rest = after;
    Some(u32::from_le_bytes(*number) as usize)
}

fn take_text<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = take_number(rest)?;
    let (text, after) = rest.split_at_checked(length)?;
    *rest = after;
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(list: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        push_text(&mut out, b"maker");
        out.extend((list.len() as u32).to_le_bytes());
        for tag in list {
            push_text(&mut out, tag.as_bytes());
        }
        out
    }

    fn flac(blocks: &[(u8, &[u8])]) -> Vec<u8> {
        let mut out = b"fLaC".to_vec();
        for (i, (kind, data)) in blocks.iter().enumerate() {
            let last = if i + 1 == blocks.len() { 0x80 } else { 0 };
            out.push(kind | last);
            out.extend(&(data.len() as u32).to_be_bytes()[1..]);
            out.extend(*data);
        }
        out.extend(b"SOUND");
        out
    }

    fn changed(file: &[u8]) -> Result<Vec<u8>, String> {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("a.flac"), dir.path().join("b.flac"));
        std::fs::write(&from, file).unwrap();
        write(
            &from,
            &to,
            &["GAIN"],
            &[("GAIN", "+1.00 dB".into())],
            |_| {},
        )?;
        assert_eq!(std::fs::read(&from).unwrap(), file, "the original stays");
        Ok(std::fs::read(&to).unwrap())
    }

    #[test]
    fn only_the_named_tags_change() {
        let info = [7; 34];
        // Two artists are two tags of one name, and both stay.
        let old = tags(&["ARTIST=A", "gain=old", "ARTIST=B", "Gain=older"]);
        let new = tags(&["ARTIST=A", "ARTIST=B", "GAIN=+1.00 dB"]);
        let picture = [9; 300];
        let from = flac(&[(0, &info), (4, &old), (6, &picture), (1, &[0; 20])]);
        let to = flac(&[(0, &info), (4, &new), (6, &picture), (1, &[0; 20])]);
        assert_eq!(changed(&from).unwrap(), to);
    }

    #[test]
    fn a_file_without_tags_gets_a_block_for_them() {
        let mut new = Vec::new();
        push_text(&mut new, VENDOR.as_bytes());
        new.extend(1u32.to_le_bytes());
        push_text(&mut new, b"GAIN=+1.00 dB");
        assert_eq!(
            changed(&flac(&[(0, &[7; 34])])).unwrap(),
            flac(&[(0, &[7; 34]), (4, &new)])
        );
    }

    #[test]
    fn an_id3_tag_in_front_stays() {
        let mut front = b"ID3\x04\x00\x00\x00\x00\x01\x02".to_vec();
        front.extend([5; 130]);
        let old = tags(&[]);
        let new = tags(&["GAIN=+1.00 dB"]);
        let from = [front.clone(), flac(&[(0, &[7; 34]), (4, &old)])].concat();
        let to = [front, flac(&[(0, &[7; 34]), (4, &new)])].concat();
        assert_eq!(changed(&from).unwrap(), to);
    }

    #[test]
    fn what_is_no_flac_file_is_refused() {
        let broken = [&[200, 0, 0, 0][..], b"short"].concat();
        for file in [
            b"not sound".to_vec(),
            b"fL".to_vec(),
            flac(&[(0, &[7; 34]), (4, &broken)]),
            flac(&[(0, &[7; 34])])[..20].to_vec(),
        ] {
            assert_eq!(changed(&file).unwrap_err(), "unreadable");
        }
    }
}
