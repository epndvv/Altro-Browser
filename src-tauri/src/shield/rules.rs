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
        fn engine(data: &[u8]) -> Engine {
            let mut engine = Engine::default();
            engine.deserialize(data).expect("bundled filter data");
            engine
        }
        Self {
            ads: engine(include_bytes!(concat!(env!("OUT_DIR"), "/ads.dat"))),
            privacy: engine(include_bytes!(concat!(env!("OUT_DIR"), "/privacy.dat"))),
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
        let tracker = privacy.then(|| self.privacy.check_network_request_subset(req, false, ads));
        if ad.as_ref().is_some_and(|r| r.important) {
            return Some(Block::Ad);
        }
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
    bundled: &'static [u8],
    minimum: usize,
}

const LISTS: [List; 3] = [
    List {
        url: "https://easylist.to/easylist/easylist.txt",
        bundled: include_bytes!("../../filters/easylist.txt.gz"),
        minimum: 60_000,
    },
    List {
        url: "https://easylist-downloads.adblockplus.org/ruadlist.txt",
        bundled: include_bytes!("../../filters/ruadlist.txt.gz"),
        minimum: 20_000,
    },
    List {
        url: "https://easylist.to/easylist/easyprivacy.txt",
        bundled: include_bytes!("../../filters/easyprivacy.txt.gz"),
        minimum: 40_000,
    },
];
const MAX_SIZE: u64 = 10 * 1024 * 1024;

impl List {
    fn read(&self, reader: impl Read) -> Option<(u64, String)> {
        let mut text = String::new();
        reader.take(MAX_SIZE + 1).read_to_string(&mut text).ok()?;
        if text.len() as u64 > MAX_SIZE
            || !text.starts_with("[Adblock Plus ")
            || text.lines().count() < self.minimum
            || text.lines().any(|line| line.len() > 128 * 1024)
        {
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
fn refresh(dir: &Path, rules: &RwLock<Arc<Rules>>, bundled: [u64; 3], client: Option<&Client>) {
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
    let [easy, ru, privacy] = std::array::from_fn(|i| {
        texts[i].take().unwrap_or_else(|| {
            let mut text = String::new();
            GzDecoder::new(LISTS[i].bundled)
                .read_to_string(&mut text)
                .expect("filter snapshot");
            text
        })
    });
    let next = Rules {
        ads: compile([easy, ru]),
        privacy: compile([privacy]),
        versions,
    };
    *rules.write().unwrap() = Arc::new(next);
}

pub(super) fn start(dir: std::path::PathBuf, rules: Arc<RwLock<Arc<Rules>>>) {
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
        let Ok(client) = Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
        else {
            return;
        };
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
            refresh(&dir, &rules, bundled, Some(&client));
            let _ = fs::write(&stamp, []);
            std::thread::sleep(day);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn snapshots_match_and_have_valid_headers() {
        let rules = Rules::bundled();
        for (i, list) in LISTS.iter().enumerate() {
            assert_eq!(
                list.read(GzDecoder::new(list.bundled)).unwrap().0,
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
