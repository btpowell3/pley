//! Artists' pictures from fanart.tv (<https://fanart.tv>), by the artist's
//! MusicBrainz id, with the key an administrator gets there for free.
//! MusicBrainz has no pictures of artists.

use std::time::Duration;

use serde::Deserialize;

use super::musicbrainz::is_mbid;
use super::{Api, ProviderError, Throttle, loose_id, nullable, text};

pub const API: &str = "https://webservice.fanart.tv/v3";
const NAME: &str = "fanart.tv";
/// A pass over a library stops asking fanart.tv after this many failures in
/// a row (fanart.tv is down or unreachable); its artists wait for the next
/// scan.
const MAX_FAILURES: u32 = 5;

/// An artist's picture and background, either missing.
#[derive(Debug, Default, PartialEq)]
pub struct ArtistPictures {
    pub picture: Option<String>,
    pub background: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Artist {
    #[serde(deserialize_with = "nullable")]
    artistthumb: Vec<Image>,
    #[serde(deserialize_with = "nullable")]
    artistbackground: Vec<Image>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Image {
    url: String,
    /// A count, sent as text.
    #[serde(deserialize_with = "loose_id")]
    likes: Option<i64>,
}

/// What became of asking fanart.tv about an artist.
#[derive(Debug, PartialEq)]
pub enum Answer {
    /// The artist's pictures, either or both missing: all fanart.tv has, or
    /// none when it isn't asked (no key, a rejected one, no MusicBrainz id).
    Pictures(ArtistPictures),
    /// fanart.tv didn't answer: the next scan asks again.
    Later,
}

/// fanart.tv over one pass of a library, with the key set when it started:
/// asked until it rejects the key, or fails [`MAX_FAILURES`] times in a row.
pub struct Pass {
    key: String,
    failures: u32,
    rejected: bool,
}

impl Pass {
    pub fn new(key: &str) -> Self {
        Self { key: key.to_owned(), failures: 0, rejected: false }
    }

    /// What an artist comes to without asking fanart.tv, once the pass no
    /// longer asks it: no pictures without a key or with a rejected one (a
    /// new key looks artists up again), the next scan once it stopped
    /// answering.
    fn skipped(&self) -> Option<Answer> {
        if self.key.is_empty() || self.rejected {
            Some(Answer::Pictures(ArtistPictures::default()))
        } else if self.failures >= MAX_FAILURES {
            Some(Answer::Later)
        } else {
            None
        }
    }

    /// What fanart.tv's answer about an artist comes to, and what it says
    /// about asking it about the next.
    fn answered(&mut self, result: Result<ArtistPictures, ProviderError>) -> Answer {
        match result {
            Ok(found) => {
                self.failures = 0;
                Answer::Pictures(found)
            }
            Err(ProviderError::NotFound) => {
                self.failures = 0;
                Answer::Pictures(ArtistPictures::default())
            }
            Err(ProviderError::Unauthorized(_)) => {
                tracing::warn!("fanart.tv rejected its key; artists' pictures wait for a new one");
                self.rejected = true;
                Answer::Pictures(ArtistPictures::default())
            }
            Err(err) => {
                self.failures += 1;
                if self.failures == MAX_FAILURES {
                    tracing::warn!("fanart.tv is not answering ({err:#}); artists' pictures wait for the next scan");
                } else {
                    tracing::debug!("fanart.tv failed: {err:#}");
                }
                Answer::Later
            }
        }
    }
}

pub struct Fanart {
    api: Api,
    base: String,
}

impl Fanart {
    pub fn new(http: reqwest::Client, base: &str) -> Self {
        Self {
            api: Api::new(http, NAME, Throttle::new(10, Duration::from_secs(1))),
            base: base.trim_end_matches('/').to_owned(),
        }
    }

    /// The pictures of the artist with MusicBrainz id `mbid`, asked in
    /// `pass`, which keeps fanart.tv from being asked again in it once it
    /// rejects the key or stops answering.
    pub async fn pictures(&self, pass: &mut Pass, mbid: &str) -> Answer {
        if let Some(answer) = pass.skipped() {
            return answer;
        }
        let result = self.artist(mbid, &pass.key).await;
        pass.answered(result)
    }

    /// The pictures of the artist with MusicBrainz id `mbid`.
    async fn artist(&self, mbid: &str, key: &str) -> Result<ArtistPictures, ProviderError> {
        // The id goes in the address: only an id's characters do.
        if !is_mbid(mbid) {
            return Err(ProviderError::NotFound);
        }
        // An administrator's personal key is a client key, which fanart.tv
        // takes on its own (project keys are for applications' developers).
        // It goes in a header, not the address, which errors may show. A key
        // with a space or a character outside ASCII, as the settings refuse,
        // isn't fanart.tv's (and one with a control character can't be sent).
        if !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(ProviderError::Unauthorized(NAME));
        }
        let request = self.api.http.get(format!("{}/music/{mbid}", self.base)).header("client-key", key);
        let artist: Artist = self.api.json(request).await?;
        Ok(ArtistPictures {
            picture: most_liked(&artist.artistthumb),
            background: most_liked(&artist.artistbackground),
        })
    }

    /// Whether fanart.tv takes `key`: the pictures of an artist it has.
    pub async fn check(&self, key: &str) -> Result<(), ProviderError> {
        // Daft Punk, whom fanart.tv has pictures of.
        self.artist("056e4f3e-d505-4dad-8ec1-d04f521cbb56", key).await.map(|_| ())
    }
}

/// The picture fanart.tv's visitors liked most; the first of those liked as much.
fn most_liked(images: &[Image]) -> Option<String> {
    let mut best: Option<(String, i64)> = None;
    for image in images {
        let Some(url) = text(Some(&image.url)) else { continue };
        let likes = image.likes.unwrap_or(0);
        if best.as_ref().is_none_or(|(_, most)| likes > *most) {
            best = Some((url, likes));
        }
    }
    best.map(|(url, _)| url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_most_liked_picture_is_chosen() {
        let answer: Artist = serde_json::from_str(
            r#"{"name": "Band", "artistthumb": [
                {"id": "1", "url": "https://assets.fanart.tv/a.jpg", "likes": "2"},
                {"id": "2", "url": "https://assets.fanart.tv/b.jpg", "likes": "7"},
                {"id": "3", "url": "https://assets.fanart.tv/c.jpg", "likes": 7},
                {"id": "4", "url": " ", "likes": "40"}],
               "artistbackground": null}"#,
        )
        .unwrap();
        assert_eq!(most_liked(&answer.artistthumb).as_deref(), Some("https://assets.fanart.tv/b.jpg"));
        assert_eq!(most_liked(&answer.artistbackground), None);
    }

    fn picture(url: &str) -> ArtistPictures {
        ArtistPictures { picture: Some(url.into()), background: None }
    }

    fn failure() -> Result<ArtistPictures, ProviderError> {
        Err(anyhow::anyhow!("fanart.tv answered HTTP 500").into())
    }

    #[test]
    fn a_pass_without_a_key_never_asks() {
        assert_eq!(Pass::new("").skipped(), Some(Answer::Pictures(ArtistPictures::default())));
    }

    #[test]
    fn a_rejected_key_stops_the_pass_asking_and_leaves_artists_looked_up() {
        let mut pass = Pass::new("key");
        assert_eq!(pass.skipped(), None);
        let rejected = pass.answered(Err(ProviderError::Unauthorized(NAME)));
        assert_eq!(rejected, Answer::Pictures(ArtistPictures::default()));
        assert_eq!(pass.skipped(), Some(Answer::Pictures(ArtistPictures::default())));
    }

    #[test]
    fn failures_in_a_row_stop_the_pass_asking_and_leave_artists_for_the_next_scan() {
        let mut pass = Pass::new("key");
        for _ in 1..MAX_FAILURES {
            assert_eq!(pass.answered(failure()), Answer::Later);
        }
        // An answer, even "no such artist", starts the count again.
        assert_eq!(pass.answered(Err(ProviderError::NotFound)), Answer::Pictures(ArtistPictures::default()));
        for _ in 1..MAX_FAILURES {
            pass.answered(failure());
        }
        assert_eq!(pass.answered(Ok(picture("a.jpg"))), Answer::Pictures(picture("a.jpg")));
        assert_eq!(pass.skipped(), None, "still asking after {} failures in a row", MAX_FAILURES - 1);

        for _ in 0..MAX_FAILURES {
            pass.answered(failure());
        }
        assert_eq!(pass.skipped(), Some(Answer::Later));
    }

    #[tokio::test]
    async fn neither_an_id_nor_a_key_that_cant_be_sent_reaches_fanart_tv() {
        // An address nothing listens on: a request sent would fail otherwise.
        let fanart = Fanart::new(reqwest::Client::new(), "http://127.0.0.1:9");
        let daft_punk = "056e4f3e-d505-4dad-8ec1-d04f521cbb56";
        assert!(matches!(fanart.artist("../tv/1?x=", "key").await, Err(ProviderError::NotFound)));
        assert!(matches!(fanart.artist(daft_punk, "k\u{e9}y").await, Err(ProviderError::Unauthorized(NAME))));
        assert!(matches!(fanart.artist(daft_punk, "k\ney").await, Err(ProviderError::Unauthorized(NAME))));
        assert!(matches!(fanart.artist(daft_punk, "two words").await, Err(ProviderError::Unauthorized(NAME))));
    }
}
