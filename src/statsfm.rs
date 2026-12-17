//! stats.fm: the listening statistics of a public stats.fm profile.
//!
//! stats.fm offers no sign-in to other apps, so a profile is connected by
//! its name, and only what that profile shows the public can be read.

use serde::{Deserialize, Serialize};

const API: &str = "https://api.stats.fm/api/v1";

/// The span the statistics cover, as stats.fm's own tabs do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Range {
    /// The last four weeks.
    #[default]
    Weeks,
    /// The last six months.
    Months,
    Lifetime,
}

impl Range {
    pub const ALL: [Range; 3] = [Range::Weeks, Range::Months, Range::Lifetime];

    fn query(self) -> &'static str {
        match self {
            Range::Weeks => "weeks",
            Range::Months => "months",
            Range::Lifetime => "lifetime",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct User {
    pub id: String,
    pub custom_id: Option<String>,
    pub display_name: String,
    pub image: Option<String>,
    pub is_plus: bool,
}

impl User {
    /// The profile's page on stats.fm.
    pub fn url(&self) -> String {
        let name = self.custom_id.as_deref().unwrap_or(&self.id);
        format!("https://stats.fm/{name}")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub streams: u64,
    pub duration_ms: u64,
    pub tracks: u64,
    pub artists: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TopTrack {
    pub name: String,
    pub artists: String,
    pub image: Option<String>,
    pub streams: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TopArtist {
    pub name: String,
    pub image: Option<String>,
    pub streams: u64,
}

/// What a profile shows for one range. Anything the profile keeps private
/// is left out rather than failing the rest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub totals: Option<Totals>,
    pub tracks: Vec<TopTrack>,
    pub artists: Vec<TopArtist>,
}

/// How often the profile played one song, over its whole history.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrackStats {
    pub streams: u64,
    pub duration_ms: u64,
}

/// What the app knows of the connected profile.
#[derive(Debug, Default)]
pub struct State {
    pub user: Option<User>,
    /// A name is being looked up, to connect it.
    pub connecting: bool,
    /// Why the last name could not be connected.
    pub error: Option<String>,
    pub range: Range,
    pub profile: crate::model::Loadable<Profile>,
    /// The song last asked about, and its answer.
    pub track_uri: Option<String>,
    pub track: crate::model::Loadable<Option<TrackStats>>,
}

/// The profile name in what the person typed: a bare name, `@name`, or a
/// link to the profile.
pub fn profile_name(input: &str) -> Option<String> {
    let mut name = input.trim();
    for prefix in ["https://", "http://", "www.", "stats.fm/", "user/", "@"] {
        name = name.strip_prefix(prefix).unwrap_or(name);
    }
    let name = name
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .trim();
    let valid = !name.is_empty()
        && !name.starts_with('.')
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    valid.then(|| name.to_string())
}

#[derive(Deserialize)]
struct Item<T> {
    item: T,
}

#[derive(Deserialize)]
struct Items<T> {
    items: T,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawStats {
    duration_ms: u64,
    count: u64,
    cardinality: RawCardinality,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawCardinality {
    tracks: u64,
    artists: u64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawName {
    name: String,
    image: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawTrack {
    id: u64,
    name: String,
    artists: Vec<RawName>,
    albums: Vec<RawName>,
    #[serde(rename = "externalIds")]
    external_ids: RawExternal,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawExternal {
    spotify: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawTopTrack {
    streams: Option<u64>,
    track: RawTrack,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawTopArtist {
    streams: Option<u64>,
    artist: RawName,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawSearch {
    tracks: Vec<RawTrack>,
}

async fn get<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    path: &str,
) -> Result<T, String> {
    let response = client
        .get(format!("{API}{path}"))
        .send()
        .await
        .map_err(|error| error.without_url().to_string())?;
    match response.status().as_u16() {
        200..=299 => {}
        404 => return Err("No stats.fm profile by that name.".into()),
        401 | 403 => return Err("This stats.fm profile keeps it private.".into()),
        429 => return Err("stats.fm is busy. Try again in a minute.".into()),
        status => return Err(format!("stats.fm answered {status}.")),
    }
    response
        .json::<T>()
        .await
        .map_err(|error| error.without_url().to_string())
}

/// The profile `name` names, by its id or its custom name.
pub async fn user(client: &reqwest::Client, name: &str) -> Result<User, String> {
    get::<Item<User>>(client, &format!("/users/{name}"))
        .await
        .map(|found| found.item)
}

/// The profile's totals and top lists for `range`.
pub async fn profile(client: &reqwest::Client, id: &str, range: Range) -> Result<Profile, String> {
    let range = range.query();
    let totals_path = format!("/users/{id}/streams/stats?range={range}");
    let tracks_path = format!("/users/{id}/top/tracks?range={range}&limit=5");
    let artists_path = format!("/users/{id}/top/artists?range={range}&limit=5");
    let (totals, tracks, artists) = tokio::join!(
        get::<Items<RawStats>>(client, &totals_path),
        get::<Items<Vec<RawTopTrack>>>(client, &tracks_path),
        get::<Items<Vec<RawTopArtist>>>(client, &artists_path),
    );
    // Nothing at all to show is an error worth telling; a private list
    // among public ones is not.
    if let (Err(error), Err(_), Err(_)) = (&totals, &tracks, &artists) {
        return Err(error.clone());
    }
    Ok(Profile {
        totals: totals.ok().map(|stats| Totals {
            streams: stats.items.count,
            duration_ms: stats.items.duration_ms,
            tracks: stats.items.cardinality.tracks,
            artists: stats.items.cardinality.artists,
        }),
        tracks: tracks
            .map(|top| {
                top.items
                    .into_iter()
                    .map(|entry| TopTrack {
                        artists: join_names(&entry.track.artists),
                        image: entry.track.albums.into_iter().find_map(|album| album.image),
                        name: entry.track.name,
                        streams: entry.streams.unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        artists: artists
            .map(|top| {
                top.items
                    .into_iter()
                    .map(|entry| TopArtist {
                        name: entry.artist.name,
                        image: entry.artist.image,
                        streams: entry.streams.unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    })
}

fn join_names(names: &[RawName]) -> String {
    names
        .iter()
        .map(|name| name.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The stats.fm id of the Spotify song `spotify_id`, called `title` by
/// `artist`. stats.fm looks songs up only by name, so the search's results
/// are matched by their Spotify id, then by title and artist.
fn matching_track(found: &[RawTrack], spotify_id: &str, title: &str, artist: &str) -> Option<u64> {
    if let Some(track) = found
        .iter()
        .find(|track| track.external_ids.spotify.iter().any(|id| id == spotify_id))
    {
        return Some(track.id);
    }
    let artist = artist.to_lowercase();
    found
        .iter()
        .find(|track| {
            track.name.eq_ignore_ascii_case(title)
                && track
                    .artists
                    .iter()
                    .any(|name| artist.contains(&name.name.to_lowercase()))
        })
        .map(|track| track.id)
}

/// How often profile `id` played the Spotify song `uri` over its whole
/// history; `None` when stats.fm doesn't know the song.
pub async fn track(
    client: &reqwest::Client,
    id: &str,
    uri: &str,
    title: &str,
    artist: &str,
) -> Result<Option<TrackStats>, String> {
    let Some(spotify_id) = uri.strip_prefix("spotify:track:") else {
        return Ok(None);
    };
    let query = urlencoding::encode(title);
    let found = get::<Items<RawSearch>>(
        client,
        &format!("/search?query={query}&type=track&limit=20"),
    )
    .await?;
    let Some(track) = matching_track(&found.items.tracks, spotify_id, title, artist) else {
        return Ok(None);
    };
    let stats = get::<Items<RawStats>>(
        client,
        &format!("/users/{id}/streams/tracks/{track}/stats?range=lifetime"),
    )
    .await?;
    Ok(Some(TrackStats {
        streams: stats.items.count,
        duration_ms: stats.items.duration_ms,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_is_named_by_its_name_or_its_link() {
        assert_eq!(profile_name(" sjoerd ").as_deref(), Some("sjoerd"));
        assert_eq!(profile_name("@sjoerd").as_deref(), Some("sjoerd"));
        assert_eq!(
            profile_name("https://stats.fm/sjoerd?tab=tracks").as_deref(),
            Some("sjoerd")
        );
        assert_eq!(
            profile_name("stats.fm/user/sjoerdgaatwakawaka/").as_deref(),
            Some("sjoerdgaatwakawaka")
        );
        assert_eq!(profile_name(""), None);
        assert_eq!(profile_name("../../etc"), None);
        assert_eq!(profile_name("a b"), None);
    }

    #[test]
    fn a_song_is_matched_by_its_spotify_id_before_its_name() {
        let found: Items<RawSearch> = serde_json::from_str(
            r#"{"items":{"tracks":[
                {"id":1,"name":"Daddy Issues","artists":[{"name":"Pouya"}],"externalIds":{"spotify":["x"]}},
                {"id":2,"name":"Daddy Issues","artists":[{"name":"The Neighbourhood"}],"externalIds":{"spotify":["5E30"]}}
            ]}}"#,
        )
        .unwrap();
        let tracks = &found.items.tracks;
        assert_eq!(matching_track(tracks, "5E30", "Daddy Issues", "x"), Some(2));
        assert_eq!(
            matching_track(tracks, "other", "daddy issues", "The Neighbourhood"),
            Some(2)
        );
        assert_eq!(
            matching_track(tracks, "other", "Afraid", "The Neighbourhood"),
            None
        );
    }

    #[test]
    fn top_lists_and_totals_read_from_stats_fm_answers() {
        let stats: Items<RawStats> = serde_json::from_str(
            r#"{"items":{"durationMs":3617114,"count":16,"playedMs":{},"cardinality":{"tracks":1,"artists":1,"albums":1}}}"#,
        )
        .unwrap();
        assert_eq!(stats.items.count, 16);
        assert_eq!(stats.items.duration_ms, 3617114);
        let top: Items<Vec<RawTopArtist>> = serde_json::from_str(
            r#"{"items":[{"position":1,"streams":140,"playedMs":1,"indicator":null,"artist":{"id":1,"name":"Ashe","image":"https://i.scdn.co/image/a"}}]}"#,
        )
        .unwrap();
        assert_eq!(top.items[0].artist.name, "Ashe");
        assert_eq!(top.items[0].streams, Some(140));
    }
}
