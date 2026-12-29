use adblock::{request::Request, Engine, FilterSet};
use flate2::read::GzDecoder;
use reqwest::blocking::Client;
use std::{
    fs,
    io::Read,
    path::Path,
    sync::{Arc, RwLock},
    time::Duration,
};

pub(super) struct Rules {
    pub ads: Engine,
    privacy: Engine,
    pub versions: [u64; 3],
}

#[derive(Debug, PartialEq)]
pub(super) enum Block {
    Ad,
    Tracker,
}

impl Rules {
    pub fn bundled() -> Self {
        fn engine(packed: &[u8]) -> Engine {
            let data = lz4_flex::block::decompress_size_prepended(packed).expect("bundled LZ4");
            let mut engine = Engine::default();
            engine.deserialize(&data).expect("bundled filter data");
            engine
        }
        Self {
            ads: engine(include_bytes!(concat!(env!("OUT_DIR"), "/ads.dat.lz4"))),
            privacy: engine(include_bytes!(concat!(env!("OUT_DIR"), "/privacy.dat.lz4"))),
            versions: [
                env!("VERSION_easylist").parse().unwrap(),
                env!("VERSION_ruadlist").parse().unwrap(),
                env!("VERSION_easyprivacy").parse().unwrap(),
            ],
        }
    }

    pub fn check(&self, req: &Request, ads: bool, privacy: bool) -> Option<Block> {
        // Respect exceptions across both engines. Count a request only once.
        let ad = ads.then(|| self.ads.check_network_request_subset(req, false, privacy));
        if ad.as_ref().is_some_and(|r| r.important) {
            return Some(Block::Ad);
        }
        let tracker = privacy.then(|| self.privacy.check_network_request_subset(req, false, ads));
        if tracker.as_ref().is_some_and(|r| r.important) {
            return Some(Block::Tracker);
        }
        if [&ad, &tracker]
            .iter()
            .any(|r| r.as_ref().is_some_and(|r| r.exception.is_some()))
        {
            return None;
        }
        if ad.is_some_and(|r| r.should_block()) {
            Some(Block::Ad)
        } else if tracker.is_some_and(|r| r.should_block()) {
            Some(Block::Tracker)
        } else {
            None
        }
    }
}

struct List {
    url: &'static str,
    minimum: usize,
}

// Only the two lists sharing one engine need text fallbacks for partial updates.
const EASYLIST: &[u8] = include_bytes!("../../filters/easylist.txt.gz");
const RUADLIST: &[u8] = include_bytes!("../../filters/ruadlist.txt.gz");
const LISTS: [List; 3] = [
    List {
        url: "https://easylist.to/easylist/easylist.txt",
        minimum: 60_000,
    },
    List {
        url: "https://easylist-downloads.adblockplus.org/ruadlist.txt",
        minimum: 20_000,
    },
    List {
        url: "https://easylist.to/easylist/easyprivacy.txt",
        minimum: 40_000,
    },
];
const MAX_SIZE: u64 = 10 * 1024 * 1024;

impl List {
    fn read(&self, reader: impl Read) -> Option<(u64, String)> {
        let mut text = String::new();
        reader.take(MAX_SIZE + 1).read_to_string(&mut text).ok()?;
        if text.len() as u64 > MAX_SIZE || !text.starts_with("[Adblock Plus ") {
            return None;
        }
        let mut lines = 0;
        for line in text.lines() {
            if line.len() > 128 * 1024 {
                return None;
            }
            lines += 1;
        }
        if lines < self.minimum {
            return None;
        }
        let version = text
            .lines()
            .take(10)
            .find_map(|s| s.strip_prefix("! Version: "))?;
        if version.len() != 12 {
            return None;
        }
        Some((version.parse().ok()?, text))
    }

    fn fetch(&self, client: &Client) -> Option<(u64, String)> {
        let response = client.get(self.url).send().ok()?;
        if response.status() != reqwest::StatusCode::OK {
            return None;
        }
        self.read(response)
    }
}

fn compile(texts: impl IntoIterator<Item = String>) -> Engine {
    let mut set = FilterSet::new(false);
    for text in texts {
        set.add_filter_list(text, Default::default());
    }
    Engine::new_with_filter_set(set)
}

// Only raw text is accepted from disk or the network. The fast binary
// deserializer above is reserved for data compiled into this executable.
fn refresh(dir: &Path, rules: &RwLock<Rules>, bundled: [u64; 3], client: Option<&Client>) {
    let mut versions = bundled;
    let mut texts: [Option<String>; 3] = Default::default();
    for (i, list) in LISTS.iter().enumerate() {
        let file = dir.join(list.url.rsplit('/').next().unwrap());
        if let Some((v, text)) = fs::File::open(&file).ok().and_then(|f| list.read(f)) {
            if v > versions[i] {
                versions[i] = v;
                texts[i] = Some(text);
            }
        }
        if let Some((v, text)) = client.and_then(|c| list.fetch(c)) {
            if v > versions[i] && super::write_file(&file, text.as_bytes()).is_ok() {
                versions[i] = v;
                texts[i] = Some(text);
            }
        }
    }
    let current = rules.read().unwrap().versions;
    if current == versions || (0..3).any(|i| versions[i] < current[i]) {
        return;
    }
    let [easy, ru, privacy] = texts;
    let fallback = |data: &[u8]| {
        let mut text = String::new();
        GzDecoder::new(data)
            .read_to_string(&mut text)
            .expect("filter snapshot");
        text
    };
    let mut ads = (current[..2] != versions[..2]).then(|| {
        compile([
            easy.unwrap_or_else(|| fallback(EASYLIST)),
            ru.unwrap_or_else(|| fallback(RUADLIST)),
            include_str!("../../filters/youtube.txt").to_owned(),
        ])
    });
    let mut trackers = privacy
        .filter(|_| current[2] != versions[2])
        .map(|text| compile([text]));

    // Compile and drop old engines outside the lock used by WebView2 requests.
    let mut active = rules.write().unwrap();
    if let Some(engine) = &mut ads {
        std::mem::swap(&mut active.ads, engine);
    }
    if let Some(engine) = &mut trackers {
        std::mem::swap(&mut active.privacy, engine);
    }
    active.versions = versions;
}

pub(super) fn start(dir: std::path::PathBuf, rules: Arc<RwLock<Rules>>) {
    std::thread::spawn(move || {
        let bundled = rules.read().unwrap().versions;
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        refresh(&dir, &rules, bundled, None);
        // Use the same TLS provider as tauri-plugin-updater, even when the
        // filter worker starts before the first application update check.
        #[allow(deprecated)] // rustls 0.23 marks ring as lacking post-quantum support.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let stamp = dir.join("last-check");
        let day = Duration::from_secs(86400);
        loop {
            let elapsed = fs::metadata(&stamp)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .unwrap_or(day);
            if elapsed < day {
                std::thread::sleep(day - elapsed);
            }
            if let Ok(client) = Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(30))
                .build()
            {
                refresh(&dir, &rules, bundled, Some(&client));
                let _ = fs::write(&stamp, []);
            }
            std::thread::sleep(day);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn youtube_rules_are_scoped_and_leave_video_and_sign_in_alone() {
        let rules = Rules::bundled();
        let source = "https://www.youtube.com/watch?v=example";
        let ad = "https://www.youtube.com/api/stats/ads?event=impression";
        let request = Request::new(ad, source, "xmlhttprequest", "GET").unwrap();
        assert!(rules.ads.url_cosmetic_resources(source).hide_selectors.contains("ytd-ad-slot-renderer"));
        assert_eq!(rules.check(&request, true, false), Some(Block::Ad));
        assert_eq!(rules.check(&request, false, false), None);
        for (url, kind) in [
            ("https://www.youtube.com/youtubei/v1/player?prettyPrint=false", "xmlhttprequest"),
            ("https://www.youtube.com/youtubei/v1/next", "xmlhttprequest"),
            ("https://rr1.googlevideo.com/videoplayback?id=example", "media"),
            ("https://accounts.google.com/ServiceLogin", "subdocument"),
            ("https://www.youtube.com/s/player/example/base.js", "script"),
        ] {
            let req = Request::new(url, source, kind, if kind == "xmlhttprequest" { "POST" } else { "GET" }).unwrap();
            assert_eq!(rules.check(&req, true, true), None, "{url}");
        }
        let local = compile([include_str!("../../filters/youtube.txt").into()]);
        for url in [source, "https://m.youtube.com/", "https://www.youtube.com.evil.test/", "https://example.org/"] {
            let expected = url == source || url == "https://m.youtube.com/";
            let req = Request::new(ad, url, "xmlhttprequest", "GET").unwrap();
            assert_eq!(local.check_network_request(&req).should_block(), expected, "{url}");
            let css = local.url_cosmetic_resources(url).hide_selectors;
            assert_eq!(css.contains("ytd-ad-slot-renderer"), expected, "{url}");
            assert!(!css.contains("ytd-video-renderer"));
        }
    }

    #[test]
    fn exceptions_apply_across_enabled_lists_only() {
        let rules = Rules {
            ads: compile(["||ad.test^".into()]),
            privacy: compile(["@@||ad.test^$domain=allow.test".into()]),
            versions: [0; 3],
        };
        let req = Request::new(
            "https://ad.test/ad.js",
            "https://allow.test",
            "script",
            "GET",
        )
        .unwrap();
        assert_eq!(rules.check(&req, true, true), None);
        assert_eq!(rules.check(&req, true, false), Some(Block::Ad));
    }

    #[test]
    fn privacy_update_preserves_ads_and_rejects_a_damaged_cache() {
        let bundled = [202601010000; 3];
        let rules = RwLock::new(Rules {
            ads: compile(["||original.test^".into()]),
            privacy: Engine::default(),
            versions: bundled,
        });
        let dir = std::env::temp_dir().join(format!("altro-filters-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("easyprivacy.txt");
        let header = "[Adblock Plus 1.1]\n! Version: 202601010001\n||tracker.test^\n";
        fs::write(&file, format!("{header}{}", "!\n".repeat(LISTS[2].minimum))).unwrap();
        refresh(&dir, &rules, bundled, None);
        fs::write(&file, "broken").unwrap();
        refresh(&dir, &rules, bundled, None);
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();

        let active = rules.read().unwrap();
        assert_eq!(active.versions[2], 202601010001);
        for (url, block) in [
            ("https://original.test/a", Block::Ad),
            ("https://tracker.test/a", Block::Tracker),
        ] {
            let req = Request::new(url, "https://example.org/", "script", "GET").unwrap();
            assert_eq!(active.check(&req, true, true), Some(block));
        }
    }

    #[test]
    fn snapshots_match_and_have_valid_headers() {
        let rules = Rules::bundled();
        let snapshots = [
            EASYLIST,
            RUADLIST,
            include_bytes!("../../filters/easyprivacy.txt.gz"),
        ];
        for (i, list) in LISTS.iter().enumerate() {
            assert_eq!(
                list.read(GzDecoder::new(snapshots[i])).unwrap().0,
                rules.versions[i]
            );
            assert!(list.read(&b"<html>not a filter</html>"[..]).is_none());
        }
        let check = |url, ads, privacy| {
            rules.check(
                &Request::new(url, "https://example.org/", "script", "GET").unwrap(),
                ads,
                privacy,
            )
        };
        assert_eq!(
            check("https://example.org/ads.bundle.js", true, true),
            Some(Block::Ad)
        );
        assert_eq!(
            check("https://mc.yandex.ru/metrika/tag.js", true, true),
            Some(Block::Tracker)
        );
        assert_eq!(check("https://example.org/main.js", true, true), None);
        assert_eq!(
            check("https://example.org/ads.bundle.js", false, true),
            None
        );
        assert_eq!(
            check("https://mc.yandex.ru/metrika/tag.js", true, false),
            None
        );
    }
}
