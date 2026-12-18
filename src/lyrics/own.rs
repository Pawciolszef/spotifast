//! The listener's own TTML lyrics: files they gave to songs, kept on this
//! computer and shown before anything a service has.
//!
//! The folder holds one TTML file for each song and `index.json`, which
//! names the song, its artists and its file. A file is never written over:
//! a replacement gets a name of its own, and the old file is deleted.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use super::{Lyrics, ttml};

/// How far apart two lengths of one recording may be. The same song on a
/// single and on its album has two addresses, and lengths a moment apart.
const SAME_RECORDING_MS: u32 = 2_000;

/// A song with TTML lyrics of the listener's own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub uri: String,
    pub title: String,
    /// The artists' names, joined with commas.
    pub artist: String,
    pub album: String,
    pub image: Option<String>,
    pub duration_ms: u32,
    /// The TTML file's name in the folder.
    pub file: String,
}

impl Entry {
    /// Whether `title` by `artist` is this song's recording under another
    /// address. Only the first artist counts: sources disagree on the rest.
    fn same_recording(&self, title: &str, artist: &str, duration_ms: u32) -> bool {
        let alike = |a: &str, b: &str| {
            let (a, b) = (a.trim(), b.trim());
            !a.is_empty() && a.to_lowercase() == b.to_lowercase()
        };
        self.duration_ms > 0
            && duration_ms > 0
            && self.duration_ms.abs_diff(duration_ms) <= SAME_RECORDING_MS
            && alike(&self.title, title)
            && alike(lead(&self.artist), lead(artist))
    }

    /// The name a copy of the file is offered under.
    pub fn copy_name(&self) -> String {
        let name = if self.artist.trim().is_empty() {
            self.title.clone()
        } else {
            format!("{} - {}", self.artist, self.title)
        };
        let name: String = name
            .chars()
            .map(|c| match c {
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
                c if c.is_control() => '_',
                c => c,
            })
            .take(100)
            .collect();
        let name = name.trim().trim_end_matches('.').trim();
        if name.is_empty() {
            "lyrics.ttml".into()
        } else {
            format!("{name}.ttml")
        }
    }
}

/// The first of some artists' names joined with commas.
fn lead(artists: &str) -> &str {
    artists.split(", ").next().unwrap_or_default()
}

/// Why a file could not be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The file could not be read.
    Unreadable,
    /// It is no TTML, or one without a word in it.
    NotLyrics,
    /// Its copy could not be written.
    NotSaved,
}

/// The songs with TTML lyrics of the listener's own, newest first.
#[derive(Default)]
pub struct Store {
    folder: PathBuf,
    entries: Vec<Entry>,
}

impl Store {
    /// Reads the index in `folder`, or starts an empty one. An index that
    /// cannot be understood is set aside rather than written over.
    pub fn load(folder: PathBuf) -> Self {
        let index = folder.join("index.json");
        let mut entries = match std::fs::read_to_string(&index) {
            Ok(text) => match serde_json::from_str::<Vec<Entry>>(&text) {
                Ok(entries) => entries,
                Err(error) => {
                    log::warn!("could not read the list of own lyrics: {error}");
                    let _ = std::fs::rename(&index, folder.join("index.unreadable.json"));
                    Vec::new()
                }
            },
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    log::warn!("could not read the list of own lyrics: {error}");
                }
                Vec::new()
            }
        };
        entries.retain(|entry| !entry.uri.is_empty() && plain_file(&entry.file));
        Self { folder, entries }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, uri: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.uri == uri)
    }

    /// The entry for a song: the one given to its address, or else to the
    /// same recording under another.
    pub fn find(&self, uri: &str, title: &str, artist: &str, duration_ms: u32) -> Option<&Entry> {
        self.get(uri).or_else(|| {
            self.entries
                .iter()
                .find(|entry| entry.same_recording(title, artist, duration_ms))
        })
    }

    /// Adds `entry` in the place of the one its song had. Returns the file
    /// that one leaves behind.
    pub fn add(&mut self, entry: Entry, files: &fastframe_file::Writer) -> Option<String> {
        let replaced = self.take(&entry.uri);
        self.entries.insert(0, entry);
        self.save(files);
        replaced.map(|entry| entry.file)
    }

    /// Takes out the entry of the song at `uri`. Returns the file it
    /// leaves behind.
    pub fn remove(&mut self, uri: &str, files: &fastframe_file::Writer) -> Option<String> {
        let removed = self.take(uri)?;
        self.save(files);
        Some(removed.file)
    }

    fn take(&mut self, uri: &str) -> Option<Entry> {
        let at = self.entries.iter().position(|entry| entry.uri == uri)?;
        Some(self.entries.remove(at))
    }

    fn save(&self, files: &fastframe_file::Writer) {
        match serde_json::to_string_pretty(&self.entries) {
            Ok(text) => files.write(
                &self.folder.join("index.json"),
                text,
                fastframe_file::Access::Default,
            ),
            Err(error) => log::warn!("could not write the list of own lyrics: {error}"),
        }
    }
}

/// Whether `name` is a file name of the kind [`import`] gives, so an index
/// changed by hand never leads out of the folder.
fn plain_file(name: &str) -> bool {
    name.strip_suffix(".ttml").is_some_and(|stem| {
        !stem.is_empty()
            && stem
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

/// Reads the TTML file at `path`: its text, and the lyrics in it.
fn read(path: &Path) -> Result<(String, Lyrics), Problem> {
    let file = std::fs::File::open(path).map_err(|_| Problem::Unreadable)?;
    let mut bytes = Vec::new();
    // One byte over the limit says the file is too large without reading
    // the rest of it.
    file.take(ttml::MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Problem::Unreadable)?;
    if bytes.len() > ttml::MAX_BYTES {
        return Err(Problem::NotLyrics);
    }
    let text = String::from_utf8(bytes).map_err(|_| Problem::NotLyrics)?;
    let lyrics = ttml::parse(&text).ok_or(Problem::NotLyrics)?;
    Ok((text, lyrics))
}

/// Copies the TTML file at `source` into `folder` for `song`, once it
/// proves to hold lyrics. Returns the song with its file's name.
pub fn import(folder: &Path, source: &Path, mut song: Entry) -> Result<Entry, Problem> {
    let (text, _) = read(source)?;
    let digest = Sha1::digest(song.uri.as_bytes());
    let name: String = digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    song.file = format!("{name}-{}.ttml", jiff::Timestamp::now().as_millisecond());
    fastframe_file::write(&folder.join(&song.file), text).map_err(|error| {
        log::warn!("could not keep a TTML file: {error}");
        Problem::NotSaved
    })?;
    Ok(song)
}

/// The lyrics in `folder`'s `file`, or `None` when it is gone or broken.
pub fn lyrics(folder: &Path, file: &str) -> Option<Lyrics> {
    read(&folder.join(file))
        .inspect_err(|problem| log::warn!("own lyrics {file}: {problem:?}"))
        .ok()
        .map(|(_, lyrics)| lyrics)
}

/// Writes a copy of `folder`'s `file` to `target`.
pub fn export(folder: &Path, file: &str, target: &Path) -> Result<(), Problem> {
    let text = std::fs::read(folder.join(file)).map_err(|_| Problem::Unreadable)?;
    fastframe_file::write(target, text).map_err(|error| {
        log::warn!("could not save a copy of a TTML file: {error}");
        Problem::NotSaved
    })
}

/// Deletes `folder`'s `file`.
pub fn delete(folder: &Path, file: &str) {
    if let Err(error) = std::fs::remove_file(folder.join(file))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("could not delete own lyrics {file}: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TTML: &str = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div>
        <p begin="1.0" end="2.0"><span begin="1.0" end="1.5">Hey</span> <span begin="1.5" end="2.0">you</span></p>
        </div></body></tt>"#;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "spotifast-own-lyrics-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn song(uri: &str) -> Entry {
        Entry {
            uri: uri.into(),
            title: "A Song".into(),
            artist: "Someone, Someone Else".into(),
            duration_ms: 200_000,
            file: "0a-1.ttml".into(),
            ..Entry::default()
        }
    }

    #[test]
    fn a_ttml_file_is_kept_read_and_copied() {
        let folder = folder("import");
        let source = folder.join("from the listener.ttml");
        std::fs::write(&source, TTML).unwrap();
        let kept = folder.join("kept");
        let entry = import(&kept, &source, song("spotify:track:a")).unwrap();
        assert!(plain_file(&entry.file), "{}", entry.file);
        let found = lyrics(&kept, &entry.file).expect("the copy reads");
        assert!(found.synced);
        assert_eq!(found.lines[0].text, "Hey you");
        let copy = folder.join("copy.ttml");
        assert_eq!(export(&kept, &entry.file, &copy), Ok(()));
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), TTML);
        delete(&kept, &entry.file);
        assert!(lyrics(&kept, &entry.file).is_none());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_file_without_lyrics_is_refused() {
        let folder = folder("refused");
        let source = folder.join("notes.ttml");
        std::fs::write(&source, "just some notes").unwrap();
        assert_eq!(
            import(&folder, &source, song("spotify:track:a")),
            Err(Problem::NotLyrics)
        );
        std::fs::write(&source, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(
            import(&folder, &source, song("spotify:track:a")),
            Err(Problem::NotLyrics)
        );
        assert_eq!(
            import(&folder, &folder.join("missing"), song("spotify:track:a")),
            Err(Problem::Unreadable)
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_index_survives_a_restart() {
        let folder = folder("index");
        let files = fastframe_file::Writer::new();
        let mut store = Store::load(folder.clone());
        assert!(store.entries().is_empty());
        assert_eq!(store.add(song("spotify:track:a"), &files), None);
        let mut again = song("spotify:track:a");
        again.file = "0a-2.ttml".into();
        assert_eq!(
            store.add(again, &files).as_deref(),
            Some("0a-1.ttml"),
            "a replacement leaves the old file to delete"
        );
        store.add(song("spotify:track:b"), &files);
        assert!(files.flush(fastframe_file::FLUSH_TIMEOUT));
        let mut store = Store::load(folder.clone());
        let uris: Vec<_> = store.entries().iter().map(|entry| &*entry.uri).collect();
        assert_eq!(uris, ["spotify:track:b", "spotify:track:a"]);
        assert_eq!(
            store.remove("spotify:track:a", &files).as_deref(),
            Some("0a-2.ttml")
        );
        assert_eq!(store.remove("spotify:track:a", &files), None);
        assert!(files.flush(fastframe_file::FLUSH_TIMEOUT));
        assert_eq!(Store::load(folder.clone()).entries().len(), 1);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn an_index_changed_by_hand_never_leads_out_of_the_folder() {
        let folder = folder("escape");
        let text = r#"[{"uri":"spotify:track:a","file":"../../settings.ttml"},
            {"uri":"spotify:track:b","file":"0a-1.ttml"}]"#;
        std::fs::write(folder.join("index.json"), text).unwrap();
        let store = Store::load(folder.clone());
        assert_eq!(store.entries().len(), 1);
        assert_eq!(store.entries()[0].uri, "spotify:track:b");
        std::fs::write(folder.join("index.json"), "{").unwrap();
        assert!(Store::load(folder.clone()).entries().is_empty());
        assert!(folder.join("index.unreadable.json").exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_same_recording_is_found_under_another_address() {
        let store = Store {
            folder: PathBuf::new(),
            entries: vec![song("spotify:track:single")],
        };
        let found = |uri: &str, title: &str, artist: &str, ms: u32| {
            store.find(uri, title, artist, ms).is_some()
        };
        assert!(found("spotify:track:single", "", "", 0), "by its address");
        assert!(found("spotify:track:album", "a song", "Someone", 201_000));
        assert!(!found("spotify:track:live", "A Song", "Someone", 260_000));
        assert!(!found("spotify:track:other", "A Song", "Another", 200_000));
        assert!(!found("spotify:track:other", "A Song", "Someone", 0));
    }

    #[test]
    fn a_copy_gets_a_name_windows_takes() {
        let mut entry = song("spotify:track:a");
        entry.title = "What? / Why...".into();
        entry.artist = "AC/DC".into();
        assert_eq!(entry.copy_name(), "AC_DC - What_ _ Why.ttml");
        entry.title = String::new();
        entry.artist = String::new();
        assert_eq!(entry.copy_name(), "lyrics.ttml");
    }
}
