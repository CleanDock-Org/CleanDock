//! Decides whether something playing is music or a video, and on which site.
//!
//! Chromium browsers label everything they play as music, so the Windows media
//! type alone cannot answer this. The tab title and the track details can.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Music,
    Video,
    /// A browser is playing something on a site that was not recognised.
    Unknown,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Site {
    pub name: &'static str,
    /// Other spellings used in tab titles.
    also: &'static [&'static str],
    hosts: &'static [&'static str],
    music: bool,
}

const fn site(
    name: &'static str,
    also: &'static [&'static str],
    hosts: &'static [&'static str],
    music: bool,
) -> Site {
    Site {
        name,
        also,
        hosts,
        music,
    }
}

pub(crate) const SITES: &[Site] = &[
    site("YouTube Music", &[], &["music.youtube.com"], true),
    site("YouTube", &[], &["youtube.com", "youtu.be"], false),
    site("Netflix", &[], &["netflix.com"], false),
    site("Twitch", &[], &["twitch.tv"], false),
    site("TikTok", &[], &["tiktok.com"], false),
    site("Vimeo", &["vimeo on vimeo"], &["vimeo.com"], false),
    site("Disney+", &["disney plus"], &["disneyplus.com"], false),
    site(
        "Prime Video",
        &["amazon prime video"],
        &["primevideo.com"],
        false,
    ),
    site("Hulu", &[], &["hulu.com"], false),
    site("HBO Max", &["max"], &["max.com", "hbomax.com"], false),
    site("Crunchyroll", &[], &["crunchyroll.com"], false),
    site("Dailymotion", &[], &["dailymotion.com"], false),
    site(
        "Bilibili",
        &["哔哩哔哩", "bilibili"],
        &["bilibili.com"],
        false,
    ),
    site("Kick", &[], &["kick.com"], false),
    site("Spotify", &["spotify – web player"], &["spotify.com"], true),
    site("SoundCloud", &[], &["soundcloud.com"], true),
    site("Apple Music", &[], &["music.apple.com"], true),
    site("Deezer", &[], &["deezer.com"], true),
    site("TIDAL", &[], &["tidal.com"], true),
    site("Pandora", &[], &["pandora.com"], true),
    site("Bandcamp", &[], &["bandcamp.com"], true),
];

/// Chromium browsers and the start of the id they report to Windows.
const BROWSERS: &[(&str, &str)] = &[
    ("chrome", "chrome.exe"),
    ("google chrome", "chrome.exe"),
    ("msedge", "msedge.exe"),
    ("microsoft edge", "msedge.exe"),
    ("microsoft", "msedge.exe"),
    ("brave", "brave.exe"),
    ("comet", "comet.exe"),
    ("vivaldi", "vivaldi.exe"),
    ("operasoftware", "opera.exe"),
    ("opera", "opera.exe"),
];

/// Executable of the Chromium browser behind a media session, if it is one.
pub fn browser_exe(source_id: &str) -> Option<&'static str> {
    let id = source_id.to_ascii_lowercase();
    let name = id.rsplit(['\\', '/']).next().unwrap_or(&id);
    if name.starts_with("microsoft.") && !name.starts_with("microsoft.microsoftedge") {
        return None;
    }
    let first = name.split('.').next().unwrap_or(name);
    BROWSERS
        .iter()
        .find(|(prefix, _)| *prefix == first)
        .map(|(_, exe)| *exe)
}

/// The site named last in a page title, as in "Clip - YouTube - Audio playing".
fn site_in_title(title: &str) -> Option<&'static Site> {
    let title = title.to_lowercase();
    let normalised = title.replace(" | ", " - ").replace(" • ", " - ");
    let found = normalised.rsplit(" - ").find_map(|part| {
        let part = part.trim();
        SITES
            .iter()
            .find(|s| s.name.to_lowercase() == part || s.also.contains(&part))
    });
    found
}

/// Pages without media details report their address as the artist.
fn site_from_host(artist: &str) -> Option<&'static Site> {
    let host = artist.trim().to_ascii_lowercase();
    let host = host
        .trim_start_matches("https://")
        .trim_start_matches("www.")
        .trim_end_matches('/');
    SITES.iter().find(|s| {
        s.hosts
            .iter()
            .any(|h| host == *h || host.strip_suffix(h).is_some_and(|rest| rest.ends_with('.')))
    })
}

/// Uploads that are only a song, even on a video site.
fn song_upload(title: &str, artist: &str) -> bool {
    let title = title.to_lowercase();
    artist.trim_end().ends_with(" - Topic")
        || [
            "official audio",
            "(audio)",
            "[audio]",
            "lyric video",
            "lyrics video",
            "(lyrics",
            "[lyrics",
            "visualizer",
            "visualiser",
            "full album",
        ]
        .iter()
        .any(|word| title.contains(word))
}

pub struct Clues<'a> {
    pub browser: bool,
    /// Windows' own media type says video. Only meaningful outside browsers.
    pub windows_video: bool,
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    /// Title of the browser tab that is playing, if it was found.
    pub tab: Option<&'a str>,
}

pub fn classify(clues: &Clues<'_>) -> (Kind, Option<&'static Site>) {
    if !clues.browser {
        let kind = if clues.windows_video {
            Kind::Video
        } else {
            Kind::Music
        };
        return (kind, None);
    }
    let site = clues
        .tab
        .and_then(site_in_title)
        .or_else(|| site_from_host(clues.artist));
    let music = site.is_some_and(|s| s.music)
        || !clues.album.trim().is_empty()
        || song_upload(clues.title, clues.artist);
    let kind = match site {
        _ if music => Kind::Music,
        Some(_) => Kind::Video,
        None => Kind::Unknown,
    };
    (kind, site)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web<'a>(title: &'a str, artist: &'a str, tab: Option<&'a str>) -> Clues<'a> {
        Clues {
            browser: true,
            windows_video: false,
            title,
            artist,
            album: "",
            tab,
        }
    }
    fn result(clues: &Clues<'_>) -> (Kind, Option<&'static str>) {
        let (kind, site) = classify(clues);
        (kind, site.map(|s| s.name))
    }

    #[test]
    fn videos_and_shorts_are_told_apart_from_songs_on_the_same_site() {
        let tab = Some("(3) A clip - YouTube - Audio playing - Memory usage - 1 GB");
        assert_eq!(
            result(&web("A clip", "Someone", tab)),
            (Kind::Video, Some("YouTube"))
        );
        for (title, artist) in [
            ("A song", "Someone - Topic"),
            ("Band - Song (Official Audio)", "Band"),
            ("Band - Song [Lyrics]", "Band"),
        ] {
            assert_eq!(result(&web(title, artist, tab)).0, Kind::Music, "{title}");
        }
        let official = web("Band - Song (Official Music Video)", "Band", tab);
        assert_eq!(result(&official).0, Kind::Video);
    }

    #[test]
    fn music_sites_and_albums_are_music() {
        let tab = Some("A song - YouTube Music - Audio playing");
        assert_eq!(
            result(&web("A song", "Band", tab)),
            (Kind::Music, Some("YouTube Music"))
        );
        let mut album = web("A song", "Band", None);
        album.album = "The album";
        assert_eq!(result(&album).0, Kind::Music);
    }

    #[test]
    fn the_site_is_never_guessed_from_words_in_a_video_title() {
        let tab = Some("Is Netflix worth it - Netflix - YouTube");
        assert_eq!(
            result(&web("Is Netflix worth it", "Reviewer", tab)).1,
            Some("YouTube")
        );
        let other = Some("My YouTube story - A small blog - Audio playing");
        assert_eq!(
            result(&web("My YouTube story", "A blog", other)),
            (Kind::Unknown, None)
        );
        assert_eq!(
            result(&web("Stream", "www.twitch.tv", None)),
            (Kind::Video, Some("Twitch"))
        );
        assert!(site_from_host("notyoutube.com").is_none());
        assert_eq!(
            site_from_host("music.youtube.com").unwrap().name,
            "YouTube Music"
        );
    }

    #[test]
    fn only_supported_browsers_are_treated_as_browsers() {
        for (id, exe) in [
            ("Comet.4N3PHVZQZSFW2P2SXBTOQFSPPU", Some("comet.exe")),
            ("Chrome.UserData.Profile1", Some("chrome.exe")),
            ("MSEdge", Some("msedge.exe")),
            (
                "Microsoft.MicrosoftEdge.Stable_8wekyb3d8bbwe!App",
                Some("msedge.exe"),
            ),
            (
                "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
                None,
            ),
            ("Spotify.exe", None),
            ("Chromecast.exe", None),
            ("", None),
        ] {
            assert_eq!(browser_exe(id), exe, "{id}");
        }
        let player = Clues {
            browser: false,
            windows_video: true,
            title: "Film",
            artist: "",
            album: "",
            tab: None,
        };
        assert_eq!(classify(&player).0, Kind::Video);
    }
}
