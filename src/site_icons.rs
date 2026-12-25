//! Real site icons for the media player, taken from the sites themselves.
//!
//! Nothing here comes from an icon service or ships with DesktopUI. A site is
//! contacted only after its own page was seen playing, over HTTPS, and only at
//! the addresses listed below. The result is kept on disk for a month.
use crate::{bus::Event, icon_art, platform::icons, protected_storage};
use anyhow::{ensure, Context, Result};
use image::RgbaImage;
use std::{
    collections::HashMap,
    io::Read,
    path::PathBuf,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
use tokio::sync::broadcast::Sender;

const MAX_ICON: u64 = 512 * 1024;
/// Pages list their icons near the top; the rest is never downloaded.
const MAX_PAGE: u64 = 192 * 1024;
const MAX_SIDE: u32 = 1024;
/// Smaller artwork looks blurry in the dock, so the next address is tried.
const MIN_SIDE: u32 = 32;
const KEPT_SIDE: u32 = 256;
const REFRESH: Duration = Duration::from_secs(30 * 24 * 60 * 60);

struct Source {
    site: &'static str,
    /// Page naming the current icon, for sites whose icon address changes.
    page: Option<&'static str>,
    /// Fixed addresses, best first.
    icons: &'static [&'static str],
    /// Hosts a page may point to for its icon.
    hosts: &'static [&'static str],
}

const fn at(site: &'static str, icons: &'static [&'static str]) -> Source {
    Source {
        site,
        page: None,
        icons,
        hosts: &[],
    }
}

const SOURCES: &[Source] = &[
    Source {
        site: "YouTube",
        page: Some("https://www.youtube.com/"),
        icons: &["https://www.youtube.com/img/favicon_144.png"],
        hosts: &["www.youtube.com"],
    },
    at(
        "YouTube Music",
        &["https://music.youtube.com/img/favicon_144.png"],
    ),
    at("Netflix", &["https://www.netflix.com/favicon.ico"]),
    at(
        "Twitch",
        &[
            "https://www.twitch.tv/apple-touch-icon.png",
            "https://www.twitch.tv/favicon.ico",
        ],
    ),
    at(
        "TikTok",
        &[
            "https://www.tiktok.com/apple-touch-icon.png",
            "https://www.tiktok.com/favicon.ico",
        ],
    ),
    at(
        "Vimeo",
        &[
            "https://f.vimeocdn.com/cms/images/apple-icon.png",
            "https://vimeo.com/favicon.ico",
        ],
    ),
    at(
        "Disney+",
        &[
            "https://www.disneyplus.com/apple-touch-icon.png",
            "https://www.disneyplus.com/favicon.ico",
        ],
    ),
    at(
        "Prime Video",
        &["https://m.media-amazon.com/images/G/01/digital/video/DVUI/favicons/apple-touch-icon-152x152.png"],
    ),
    // hulu.com itself sends some countries to Disney+, which has another icon.
    at(
        "Hulu",
        &["https://assetshuluimcom-a.akamaihd.net/h3o/icons/favicon.ico.png"],
    ),
    at(
        "HBO Max",
        &["https://www.hbomax.com/dotcom/img/hbomax/apple-touch-icon.png"],
    ),
    at(
        "Crunchyroll",
        &["https://www.crunchyroll.com/build/assets/img/favicons/favicon-v2-96x96.png"],
    ),
    Source {
        site: "Dailymotion",
        page: Some("https://www.dailymotion.com/"),
        icons: &[],
        hosts: &["static.neon-ssr.dailymotion.com"],
    },
    at("Bilibili", &["https://www.bilibili.com/favicon.ico"]),
    at(
        "Kick",
        &[
            "https://kick.com/apple-icon.png",
            "https://kick.com/favicon.ico",
        ],
    ),
    at("Spotify", &["https://open.spotify.com/favicon.ico"]),
    Source {
        site: "SoundCloud",
        page: Some("https://soundcloud.com/"),
        icons: &["https://soundcloud.com/favicon.ico"],
        hosts: &["a-v2.sndcdn.com"],
    },
    at(
        "Apple Music",
        &["https://music.apple.com/assets/favicon/favicon-180.png"],
    ),
    Source {
        site: "Deezer",
        page: Some("https://www.deezer.com/en/"),
        icons: &["https://www.deezer.com/favicon.ico"],
        hosts: &["cdn-files.dzcdn.net"],
    },
    at("TIDAL", &["https://tidal.com/favicon.ico"]),
    at(
        "Pandora",
        &[
            "https://www.pandora.com/apple-touch-icon.png",
            "https://www.pandora.com/favicon.ico",
        ],
    ),
    Source {
        site: "Bandcamp",
        page: Some("https://bandcamp.com/"),
        icons: &[],
        hosts: &["s4.bcbits.com"],
    },
];

/// Texture key of a site's icon. No file path contains this prefix.
pub fn key(site: &str) -> String {
    format!("site-icon:{}", slug(site))
}

fn slug(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase()
}

fn cache_path(site: &str) -> Option<PathBuf> {
    let dir = dirs::cache_dir()?.join("DesktopUI").join("site-icons");
    Some(dir.join(format!("{}.png", slug(site))))
}

fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent("DesktopUI")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .https_only(true)
        .referer(false)
        // A redirect can lead to a different brand, so none is followed.
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

fn get(client: &reqwest::blocking::Client, url: &str) -> Result<reqwest::blocking::Response> {
    let response = client.get(url).send()?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "Status {}",
        response.status()
    );
    Ok(response)
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let start = lower.find(&format!(" {name}="))? + name.len() + 2;
    let value = &tag[start..];
    let quote = value.chars().next()?;
    if quote == '"' || quote == '\'' {
        value[1..].split(quote).next()
    } else {
        value.split([' ', '>']).next()
    }
}

/// Icons a page declares for itself on `hosts`, largest first.
fn declared_icons(page: &reqwest::Url, html: &str, hosts: &[&str]) -> Vec<reqwest::Url> {
    let mut found: Vec<(u32, reqwest::Url)> = html
        .split("<link")
        .skip(1)
        .filter_map(|rest| {
            let tag = &rest[..rest.find('>')?];
            let rel = attribute(tag, "rel")?.to_ascii_lowercase();
            let apple = rel.starts_with("apple-touch-icon");
            if !apple && !rel.split(' ').any(|word| word == "icon") {
                return None;
            }
            let url = page
                .join(&attribute(tag, "href")?.replace("&amp;", "&"))
                .ok()?;
            let trusted = url.scheme() == "https"
                && url.port_or_known_default() == Some(443)
                && url.host_str().is_some_and(|host| hosts.contains(&host));
            if !trusted || url.path().ends_with(".svg") {
                return None;
            }
            let side = attribute(tag, "sizes")
                .and_then(|sizes| sizes.split(['x', 'X']).next()?.parse().ok())
                .unwrap_or(if apple { 120 } else { 16 });
            Some((side, url))
        })
        .collect();
    found.sort_by_key(|(side, _)| std::cmp::Reverse(*side));
    found.into_iter().map(|(_, url)| url).collect()
}

fn decode(bytes: &[u8]) -> Result<RgbaImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    ensure!(
        matches!(
            reader.format(),
            Some(image::ImageFormat::Png | image::ImageFormat::Ico)
        ),
        "Not an icon"
    );
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode()?.into_rgba8();
    ensure!(
        image.width().min(image.height()) >= MIN_SIDE,
        "Icon too small"
    );
    ensure!(image.pixels().any(|p| p[3] > 0), "Icon is empty");
    Ok(image)
}

/// Touch icons are full squares that the device is meant to round off.
fn round_square(image: &mut RgbaImage) {
    let (w, h) = image.dimensions();
    let corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)];
    if corners.iter().any(|&(x, y)| image.get_pixel(x, y)[3] < 250) {
        return;
    }
    let radius = w.min(h) as f32 * 0.22;
    for (x, y, p) in image.enumerate_pixels_mut() {
        let from_edge = |at: u32, side: u32| {
            let at = at as f32 + 0.5;
            (radius - at.min(side as f32 - at)).max(0.0)
        };
        let out = from_edge(x, w).hypot(from_edge(y, h)) - radius;
        p[3] = (f32::from(p[3]) * (0.5 - out).clamp(0.0, 1.0)).round() as u8;
    }
}

fn download(source: &Source) -> Result<RgbaImage> {
    let client = client()?;
    let mut urls = Vec::new();
    if let Some(page) = source.page {
        let declared = get(&client, page).and_then(|response| {
            let mut html = Vec::new();
            response.take(MAX_PAGE).read_to_end(&mut html)?;
            let html = String::from_utf8_lossy(&html);
            Ok(declared_icons(
                &reqwest::Url::parse(page)?,
                &html,
                source.hosts,
            ))
        });
        match declared {
            Ok(declared) => urls.extend(declared.into_iter().take(2)),
            Err(error) => tracing::info!("{} page has no icon to read: {error}", source.site),
        }
    }
    for icon in source.icons {
        urls.push(reqwest::Url::parse(icon)?);
    }
    let mut last = None;
    for url in urls {
        let icon = get(&client, url.as_str()).and_then(|response| {
            let mut bytes = Vec::new();
            response.take(MAX_ICON + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() as u64 <= MAX_ICON, "Icon file too large");
            decode(&bytes)
        });
        match icon {
            Ok(mut icon) => {
                if icon.width().max(icon.height()) > KEPT_SIDE {
                    icon = image::DynamicImage::from(icon)
                        .resize(KEPT_SIDE, KEPT_SIDE, image::imageops::FilterType::Lanczos3)
                        .into_rgba8();
                }
                round_square(&mut icon);
                return Ok(icon);
            }
            Err(error) => last = Some(error),
        }
    }
    Err(last.context("The site lists no icon")?)
}

fn load(site: &str) -> Option<(RgbaImage, bool)> {
    let path = cache_path(site)?;
    let bytes = protected_storage::read(&path, MAX_ICON as usize).ok()?;
    let stale = std::fs::metadata(&path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|age| age > REFRESH);
    Some((decode(&bytes).ok()?, stale))
}

fn save(site: &str, icon: &RgbaImage) -> Result<()> {
    let mut png = std::io::Cursor::new(Vec::new());
    icon.write_to(&mut png, image::ImageFormat::Png)?;
    let path = cache_path(site).context("No cache folder")?;
    protected_storage::write_atomic(&path, png.get_ref())?;
    Ok(())
}

fn publish(tx: &Sender<Event>, site: &str, mut icon: RgbaImage) {
    icon_art::premultiply(&mut icon);
    let edge = icons::texture_edge();
    let icon = icon_art::fit(&icon_art::trim(icon), edge);
    let _ = tx.send(Event::Icon {
        key: key(site),
        size: [edge as usize; 2],
        rgba: Arc::new(icon.into_raw()),
    });
}

/// Starts the worker. Send it a site to have that site's icon published.
pub fn spawn(tx: Sender<Event>) -> mpsc::SyncSender<&'static str> {
    let (request_tx, request_rx) = mpsc::sync_channel::<&'static str>(8);
    let worker = move || {
        let mut failures: HashMap<&str, (u32, Instant)> = HashMap::new();
        while let Ok(site) = request_rx.recv() {
            let Some(source) = SOURCES.iter().find(|s| s.site == site) else {
                continue;
            };
            if let Some((icon, stale)) = load(site) {
                publish(&tx, site, icon);
                if !stale {
                    continue;
                }
            }
            // Wait 2 minutes after a failure, then longer each time, up to an hour.
            let failed = failures.get(site).copied();
            if failed.is_some_and(|(count, at)| {
                at.elapsed() < Duration::from_secs(60 * (1 << count.min(6)).min(60))
            }) {
                continue;
            }
            match download(source) {
                Ok(icon) => {
                    failures.remove(site);
                    if let Err(error) = save(site, &icon) {
                        tracing::warn!("Could not keep the {} icon: {error}", site);
                    }
                    publish(&tx, site, icon);
                }
                Err(error) => {
                    tracing::warn!("Could not get the {} icon: {error}", site);
                    let count = failed.map_or(1, |(count, _)| count + 1);
                    failures.insert(site, (count, Instant::now()));
                }
            }
        }
    };
    if let Err(error) = std::thread::Builder::new()
        .name("desktopui-site-icons".into())
        .spawn(worker)
    {
        tracing::warn!("Site icons are unavailable: {error}");
    }
    request_tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn every_known_site_has_one_https_source() {
        for site in crate::media_kind::SITES {
            let sources: Vec<_> = SOURCES.iter().filter(|s| s.site == site.name).collect();
            assert_eq!(sources.len(), 1, "{}", site.name);
            let source = sources[0];
            assert!(source.page.is_some() || !source.icons.is_empty());
            assert_eq!(source.page.is_some(), !source.hosts.is_empty());
            for url in source.icons.iter().chain(source.page.iter()) {
                assert!(url.starts_with("https://"), "{url}");
            }
        }
        assert_eq!(SOURCES.len(), crate::media_kind::SITES.len());
        let slugs: std::collections::HashSet<_> = SOURCES.iter().map(|s| slug(s.site)).collect();
        assert_eq!(slugs.len(), SOURCES.len());
    }

    #[test]
    fn a_page_can_only_name_icons_on_its_own_hosts() {
        let page = reqwest::Url::parse("https://www.example.com/").unwrap();
        let html = r#"<link rel="stylesheet" href="/a.css"><link rel="icon" href="/small.png" sizes="32x32">
            <link href='https://cdn.example.com/big.png?a=1&amp;b=2' rel='icon' sizes='144x144'>
            <link rel="apple-touch-icon" href="/touch.png"><link rel="mask-icon" href="/mask.png">
            <link rel="icon" href="https://other.test/fake.png" sizes="512x512">
            <link rel="icon" href="http://www.example.com/plain.png" sizes="256x256">
            <link rel="icon" href="data:image/png;base64,AAAA"><link rel="icon" href="/x.svg" sizes="any"><link rel="icon"#;
        let found: Vec<_> = declared_icons(&page, html, &["www.example.com", "cdn.example.com"])
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(
            found,
            [
                "https://cdn.example.com/big.png?a=1&b=2",
                "https://www.example.com/touch.png",
                "https://www.example.com/small.png",
            ]
        );
    }

    #[test]
    fn only_real_icons_of_a_usable_size_are_accepted() {
        let png = |side: u32, alpha: u8| {
            let mut out = std::io::Cursor::new(Vec::new());
            RgbaImage::from_pixel(side, side, Rgba([255, 0, 0, alpha]))
                .write_to(&mut out, image::ImageFormat::Png)
                .unwrap();
            out.into_inner()
        };
        assert!(decode(&png(64, 255)).is_ok());
        assert!(decode(&png(16, 255)).is_err());
        assert!(decode(&png(64, 0)).is_err());
        assert!(decode(&png(MAX_SIDE + 1, 255)).is_err());
        assert!(decode(b"<!DOCTYPE html><title>Not found</title>").is_err());
    }

    #[test]
    fn full_squares_are_rounded_and_shaped_logos_are_untouched() {
        let mut square = RgbaImage::from_pixel(100, 100, Rgba([9, 9, 9, 255]));
        round_square(&mut square);
        assert_eq!(square.get_pixel(0, 0)[3], 0);
        assert_eq!(square.get_pixel(99, 99)[3], 0);
        assert_eq!(square.get_pixel(50, 0)[3], 255);
        assert_eq!(square.get_pixel(50, 50)[3], 255);
        let mut logo = square.clone();
        round_square(&mut logo);
        assert_eq!(logo, square);
    }

    /// Asks the real sites. Run by hand: cargo test -- --ignored site_icons
    #[test]
    #[ignore = "needs the internet"]
    fn live_sites_still_serve_their_icons() {
        let out = std::env::var_os("SITE_ICONS_OUT").map(PathBuf::from);
        let failed: Vec<_> = std::thread::scope(|scope| {
            let jobs: Vec<_> = SOURCES
                .iter()
                .map(|source| (source, scope.spawn(move || download(source))))
                .collect();
            jobs.into_iter()
                .filter_map(|(source, job)| match job.join().unwrap() {
                    Ok(icon) => {
                        if let Some(out) = &out {
                            icon.save(out.join(format!("{}.png", slug(source.site))))
                                .unwrap();
                        }
                        None
                    }
                    Err(error) => Some(format!("{}: {error}", source.site)),
                })
                .collect()
        });
        assert!(failed.is_empty(), "{failed:#?}");
    }
}
