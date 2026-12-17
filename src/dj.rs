//! Spotify DJ's spoken segments. Between songs the DJ talks, and Spotify
//! reports that moment as something that is neither a song nor an episode.
//! Left as it was, Spotifast dropped it and went straight to the next song;
//! here it becomes a stand-in item, so the player shows that the DJ is
//! talking until the song begins.

use crate::api::models::{Album, ArtistRef, Image, PlayableItem, PlaybackState, Track};

/// Spotify DJ's own playlist context.
pub const CONTEXT_URI: &str = "spotify:playlist:37i9dQZF1EYkqdzj48dyYq";
/// The stand-in item's address: no song has it, so nothing mistakes it for one.
pub const NARRATION_URI: &str = "spotify:dj:narration";

/// Whether playback comes from Spotify DJ.
pub fn is_dj(state: &PlaybackState) -> bool {
    state
        .context
        .as_ref()
        .is_some_and(|context| context.uri == CONTEXT_URI)
}

/// Whether an item is the DJ's spoken segment.
pub fn is_narration(uri: &str) -> bool {
    uri == NARRATION_URI
}

/// The item shown while the DJ talks.
pub fn narration(duration_ms: u32, images: Vec<Image>) -> PlayableItem {
    PlayableItem::Track(Track {
        id: None,
        // English; the app shows its translation (see `App::now_playing`).
        name: "DJ is speaking…".into(),
        uri: NARRATION_URI.into(),
        duration_ms,
        artists: vec![ArtistRef {
            id: None,
            name: "Spotify DJ".into(),
            uri: None,
        }],
        album: Some(Album {
            name: "DJ".into(),
            images,
            ..Default::default()
        }),
        is_playable: Some(false),
        ..Default::default()
    })
}

/// Fills in the DJ's spoken segment where Spotify reported playback from DJ
/// with no song or episode in it.
pub fn mark_speaking(state: &mut PlaybackState) {
    let not_music = state
        .currently_playing_type
        .as_deref()
        .is_some_and(|kind| kind != "track" && kind != "episode");
    if is_dj(state) && (state.item.is_none() || not_music) {
        if state.item.is_none() {
            log::info!(
                "dj: speaking (reported as {:?})",
                state.currently_playing_type
            );
        }
        state.item = Some(narration(0, Vec::new()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::models::Context;

    fn dj_state() -> PlaybackState {
        PlaybackState {
            context: Some(Context {
                uri: CONTEXT_URI.into(),
                kind: "playlist".into(),
            }),
            is_playing: true,
            ..Default::default()
        }
    }

    #[test]
    fn dj_with_nothing_playing_is_the_dj_talking() {
        let mut state = dj_state();
        mark_speaking(&mut state);
        assert_eq!(state.item.as_ref().map(PlayableItem::uri), Some(NARRATION_URI));
    }

    #[test]
    fn a_song_from_dj_stays_the_song() {
        let mut state = dj_state();
        state.item = Some(PlayableItem::Track(Track {
            uri: "spotify:track:a".into(),
            ..Default::default()
        }));
        state.currently_playing_type = Some("track".into());
        mark_speaking(&mut state);
        assert_eq!(state.item.as_ref().map(PlayableItem::uri), Some("spotify:track:a"));
    }

    #[test]
    fn nothing_playing_elsewhere_stays_nothing() {
        let mut state = PlaybackState::default();
        mark_speaking(&mut state);
        assert!(state.item.is_none());
    }
}
