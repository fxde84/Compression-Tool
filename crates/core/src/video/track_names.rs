//! Read the track-local names written by OBS when FFprobe omits them from stream tags.
use crate::media::check_cancel;
use anyhow::{Result, ensure};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::AtomicBool;

const MAX_HEADERS: usize = 16_384;
const MAX_NAME_BYTES: u64 = 1024;

struct Atom {
    kind: [u8; 4],
    body: Range<u64>,
}

struct Atoms<'a> {
    file: File,
    headers_left: usize,
    cancel: &'a AtomicBool,
}

impl Atoms<'_> {
    fn next(&mut self, siblings: &mut Range<u64>) -> Result<Option<Atom>> {
        check_cancel(self.cancel)?;
        if siblings.is_empty() {
            return Ok(None);
        }
        ensure!(
            self.headers_left > 0,
            "Zu viele MP4-Boxen für die Spurnamensuche"
        );
        self.headers_left -= 1;
        let remaining = siblings.end - siblings.start;
        ensure!(remaining >= 8, "Unvollständiger MP4-Boxkopf");
        self.file.seek(SeekFrom::Start(siblings.start))?;
        let mut header = [0; 8];
        self.file.read_exact(&mut header)?;
        let (size, header_size) = match u32::from_be_bytes(header[..4].try_into()?) {
            0 => (remaining, 8),
            1 => {
                ensure!(remaining >= 16, "Unvollständiger langer MP4-Boxkopf");
                let mut large = [0; 8];
                self.file.read_exact(&mut large)?;
                (u64::from_be_bytes(large), 16)
            }
            size => (u64::from(size), 8),
        };
        ensure!(
            (header_size..=remaining).contains(&size),
            "Ungültige MP4-Boxgröße"
        );
        let body = siblings.start + header_size..siblings.start + size;
        siblings.start = body.end;
        Ok(Some(Atom {
            kind: header[4..].try_into()?,
            body,
        }))
    }

    fn track_id(&mut self, body: Range<u64>) -> Result<Option<u32>> {
        let mut prefix = [0; 24];
        let count = (body.end - body.start).min(prefix.len() as u64) as usize;
        self.file.seek(SeekFrom::Start(body.start))?;
        self.file.read_exact(&mut prefix[..count])?;
        // tkhd FullBox flags, followed by two version-dependent timestamps and the ID.
        let offset = match prefix[0] {
            0 => 12,
            1 => 20,
            _ => return Ok(None),
        };
        if count < offset + 4 {
            return Ok(None);
        }
        let id = u32::from_be_bytes(prefix[offset..offset + 4].try_into()?);
        Ok((id != 0).then_some(id))
    }

    fn name(&mut self, body: Range<u64>) -> Result<Option<String>> {
        let len = body.end - body.start;
        if !(1..=MAX_NAME_BYTES).contains(&len) {
            return Ok(None);
        }
        let mut bytes = vec![0; len as usize];
        self.file.seek(SeekFrom::Start(body.start))?;
        self.file.read_exact(&mut bytes)?;
        let Ok(label) = std::str::from_utf8(&bytes) else {
            return Ok(None);
        };
        let label = label.trim_end_matches('\0');
        Ok(
            (!label.trim().is_empty() && !label.chars().any(char::is_control))
                .then(|| label.to_owned()),
        )
    }

    fn track(&mut self, mut children: Range<u64>) -> Result<(Option<u32>, Option<String>)> {
        let mut id = None;
        let mut name = None;
        let mut saw_header = false;
        let mut saw_name = false;
        while let Some(atom) = self.next(&mut children)? {
            match &atom.kind {
                b"tkhd" => {
                    ensure!(!saw_header, "Mehrdeutige MP4-Track-ID");
                    saw_header = true;
                    id = self.track_id(atom.body)?;
                }
                b"udta" => {
                    let mut fields = atom.body;
                    while let Some(field) = self.next(&mut fields)? {
                        if &field.kind == b"name" {
                            name = if saw_name {
                                None
                            } else {
                                self.name(field.body)?
                            };
                            saw_name = true;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok((id, name))
    }
}

pub(super) fn read(path: &Path, cancel: &AtomicBool) -> Result<BTreeMap<u32, String>> {
    check_cancel(cancel)?;
    let file = File::open(path)?;
    let mut top = 0..file.metadata()?.len();
    let mut atoms = Atoms {
        file,
        headers_left: MAX_HEADERS,
        cancel,
    };
    let mut names = BTreeMap::new();
    while let Some(movie) = atoms.next(&mut top)? {
        if &movie.kind != b"moov" {
            continue;
        }
        let mut children = movie.body;
        while let Some(child) = atoms.next(&mut children)? {
            if &child.kind == b"trak" {
                let (id, name) = atoms.track(child.body)?;
                if let Some(id) = id {
                    // Even an unnamed second track makes that ID ambiguous.
                    names
                        .entry(id)
                        .and_modify(|old| *old = None)
                        .or_insert(name);
                }
            }
        }
        // All track headers belong to the movie box. Fragment boxes that follow
        // it in a long recording cannot add names to its track definitions.
        break;
    }
    Ok(names
        .into_iter()
        .filter_map(|(id, name)| Some((id, name?)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn atom(kind: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
        [
            ((bytes.len() + 8) as u32).to_be_bytes().as_slice(),
            kind,
            bytes,
        ]
        .concat()
    }

    fn track(id: u32, version: u8, names: &[&[u8]]) -> Vec<u8> {
        let mut header = vec![0; if version == 1 { 20 } else { 12 }];
        header[0] = version;
        header.extend(id.to_be_bytes());
        let fields = names
            .iter()
            .flat_map(|bytes| atom(b"name", bytes))
            .collect::<Vec<_>>();
        atom(
            b"trak",
            &[atom(b"udta", &fields), atom(b"tkhd", &header)].concat(),
        )
    }

    fn read_test(bytes: &[u8]) -> Result<BTreeMap<u32, String>> {
        let mut temp = tempfile::NamedTempFile::new()?;
        temp.write_all(bytes)?;
        read(temp.path(), &AtomicBool::new(false))
    }

    #[test]
    fn reads_obs_fixture_by_container_id() -> Result<()> {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/obs-hybrid-2spuren.mp4");
        let names = read(&fixture, &AtomicBool::new(false))?;
        assert_eq!(names.get(&2).map(String::as_str), Some("Spiel"));
        assert_eq!(names.get(&3).map(String::as_str), Some("Mikrofon"));
        Ok(())
    }

    #[test]
    fn long_boxes_unicode_and_ambiguous_names() -> Result<()> {
        let tracks = [
            track(19, 1, &["Mikrofon · Grüße 🎤".as_bytes()]),
            track(7, 0, &[b"Spiel"]),
            track(7, 0, &[]),
            track(8, 0, &[b"A", b"B"]),
            track(31, 0, &[&[0xff]]),
            track(32, 0, &[&[b'x'; MAX_NAME_BYTES as usize + 1]]),
            atom(b"free", &track(5, 0, &[b"nested"])),
        ]
        .concat();
        let mut bytes = [
            1u32.to_be_bytes().as_slice(),
            b"moov",
            &((tracks.len() + 16) as u64).to_be_bytes(),
        ]
        .concat();
        bytes.extend(tracks);
        assert_eq!(
            read_test(&bytes)?,
            BTreeMap::from([(19, "Mikrofon · Grüße 🎤".into())])
        );
        Ok(())
    }

    #[test]
    fn skips_all_media_fragments_after_the_movie() -> Result<()> {
        let mut bytes = atom(b"moov", &track(23, 0, &[b"Kommentar"]));
        bytes.extend(atom(b"free", &[]).repeat(MAX_HEADERS + 1));
        assert_eq!(
            read_test(&bytes)?.get(&23).map(String::as_str),
            Some("Kommentar")
        );
        Ok(())
    }

    #[test]
    fn rejects_truncated_and_excessive_headers() {
        assert!(read_test(&atom(b"moov", &[0; 7])).is_err());
        assert!(
            read_test(
                &[
                    1u32.to_be_bytes().as_slice(),
                    b"mdat",
                    &u64::MAX.to_be_bytes()
                ]
                .concat()
            )
            .is_err()
        );
        assert!(read_test(&atom(b"free", &[]).repeat(MAX_HEADERS + 1)).is_err());
    }
}
