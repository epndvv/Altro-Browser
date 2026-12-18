use super::{database, web, Link, Profile};
use crate::models::{DownloadEntry, HistoryEntry};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

fn collect(node: &Value, path: &mut Vec<String>, out: &mut Vec<Link>) {
    let name = node["name"].as_str().unwrap_or_default().trim();
    if let Some(url) = node["url"].as_str().and_then(web) {
        out.push((name.into(), url, path.clone()));
    }
    if let Some(children) = node["children"].as_array() {
        if !name.is_empty() {
            path.push(name.into());
        }
        for child in children {
            collect(child, path, out)
        }
        if !name.is_empty() {
            path.pop();
        }
    }
}

pub(super) fn bookmarks(p: &Profile) -> Option<Vec<Link>> {
    let mut out = vec![];
    if !p.firefox {
        let json = super::json(&p.dir.join("Bookmarks"))?;
        for root in json["roots"].as_object()?.values() {
            collect(root, &mut vec![], &mut out)
        }
        return Some(out);
    }
    let db = database(&p.dir.join("places.sqlite")).ok()?;
    let mut folders = HashMap::<i64, (i64, String)>::new();
    if let Ok(mut stmt) =
        db.prepare("SELECT id,parent,coalesce(title,'') FROM moz_bookmarks WHERE type=2")
    {
        let mut rows = stmt.query([]).ok()?;
        while let Some(row) = rows.next().ok()? {
            folders.insert(row.get(0).ok()?, (row.get(1).ok()?, row.get(2).ok()?));
        }
    }
    let mut stmt=db.prepare("SELECT coalesce(b.title,p.title,''),p.url,b.parent
        FROM moz_bookmarks b JOIN moz_places p ON b.fk=p.id WHERE b.type=1 ORDER BY b.parent,b.position")
        .or_else(|_|db.prepare("SELECT coalesce(b.title,p.title,''),p.url,0
        FROM moz_bookmarks b JOIN moz_places p ON b.fk=p.id WHERE b.type=1 ORDER BY b.id")).ok()?;
    let mut rows = stmt.query([]).ok()?;
    while let Some(row) = rows.next().ok()? {
        let Some(url) = web(&row.get::<_, String>(1).ok()?) else {
            continue;
        };
        let mut parent: i64 = row.get(2).ok()?;
        let mut path = vec![];
        let mut seen = HashSet::new();
        while let Some((next, name)) = folders.get(&parent) {
            if *next == 0 || !seen.insert(parent) || seen.len() > 128 {
                break;
            }
            if !name.trim().is_empty() {
                path.push(name.clone());
            }
            parent = *next;
        }
        path.reverse();
        out.push((row.get(0).ok()?, url, path));
    }
    Some(out)
}

fn journal(p: &Profile) -> Option<Connection> {
    database(&p.dir.join(if p.firefox {
        "places.sqlite"
    } else {
        "History"
    }))
    .ok()
}

// Use individual visits when the journal still has them. Keep aggregate-only
// records from compacted profiles too, without multiplying their visit count.
pub(super) fn history(p: &Profile) -> Option<Vec<HistoryEntry>> {
    let (visits, summary) = if p.firefox {
        ("SELECT p.url,coalesce(p.title,''),CASE WHEN v.id IS NULL THEN p.visit_count ELSE 1 END,
         coalesce(v.visit_date,p.last_visit_date)/1000000 FROM moz_places p
         LEFT JOIN moz_historyvisits v ON v.place_id=p.id WHERE p.hidden=0",
         "SELECT url,coalesce(title,''),visit_count,last_visit_date/1000000 FROM moz_places WHERE last_visit_date>0 AND hidden=0")
    } else {
        ("SELECT u.url,coalesce(u.title,''),CASE WHEN v.id IS NULL THEN u.visit_count ELSE 1 END,
         coalesce(v.visit_time,u.last_visit_time)/1000000-11644473600 FROM urls u
         LEFT JOIN visits v ON v.url=u.id WHERE u.hidden=0",
         "SELECT url,coalesce(title,''),visit_count,last_visit_time/1000000-11644473600 FROM urls WHERE last_visit_time>0 AND hidden=0")
    };
    let db = journal(p)?;
    let mut stmt = db.prepare(visits).or_else(|_| db.prepare(summary)).ok()?;
    let mut rows = stmt.query([]).ok()?;
    let mut out = vec![];
    while let Some(row) = rows.next().ok()? {
        let Ok(raw) = row.get::<_, String>(0) else {
            continue;
        };
        let Some(url) = web(&raw) else { continue };
        let Some(visited_at) = timestamp(row.get(3).ok()) else {
            continue;
        };
        out.push(HistoryEntry {
            id: String::new(),
            url,
            title: row.get(1).unwrap_or_default(),
            visit_count: row.get::<_, i64>(2).unwrap_or(1).max(1) as u64,
            visited_at,
        });
    }
    Some(out)
}

fn timestamp(value: Option<i64>) -> Option<u64> {
    value
        .filter(|v| (1..=253402300799).contains(v))
        .map(|v| v as u64)
}

// Import the log only. A path from another application must never give its
// profile permission to open, resume or delete a local file through Altro.
pub(super) fn downloads(p: &Profile) -> Option<Vec<DownloadEntry>> {
    let db = journal(p)?;
    let sql = if p.firefox {
        "SELECT p.url, dest.content, dest.dateAdded/1000000, meta.content
         FROM moz_annos dest JOIN moz_anno_attributes attr ON attr.id=dest.anno_attribute_id
         JOIN moz_places p ON p.id=dest.place_id
         LEFT JOIN moz_annos meta ON meta.place_id=p.id AND meta.anno_attribute_id=
         (SELECT id FROM moz_anno_attributes WHERE name='downloads/metaData')
         WHERE attr.name='downloads/destinationFileURI'"
    } else {
        "SELECT c.url,d.target_path,d.start_time/1000000-11644473600,d.received_bytes,
         d.end_time/1000000-11644473600,d.state FROM downloads d JOIN downloads_url_chains c
         ON d.id=c.id AND c.chain_index=0 WHERE d.state IN (1,2,3)"
    };
    let mut stmt = db.prepare(sql).ok()?;
    let mut rows = stmt.query([]).ok()?;
    let mut out = vec![];
    while let Some(row) = rows.next().ok()? {
        let Some(started_at) = timestamp(row.get(2).ok()) else {
            continue;
        };
        let Some(url) = row.get::<_, String>(0).ok().and_then(|s| web(&s)) else {
            continue;
        };
        let raw: String = row.get(1).unwrap_or_default();
        let path = if p.firefox {
            tauri::Url::parse(&raw)
                .ok()
                .and_then(|u| u.to_file_path().ok())
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or(raw)
        } else {
            raw
        };
        let file_name = path
            .rsplit(['/', '\\'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("Загрузка")
            .to_owned();
        let (received_bytes, finished_at, state) = if p.firefox {
            let meta: Value = serde_json::from_str(&row.get::<_, String>(3).unwrap_or_default())
                .unwrap_or_default();
            (
                meta["fileSize"].as_u64().unwrap_or_default(),
                timestamp(meta["endTime"].as_i64().map(|t| t / 1000)),
                match meta["state"].as_i64() {
                    Some(1) => "completed",
                    Some(3) => "cancelled",
                    _ => "failed",
                },
            )
        } else {
            (
                row.get(3).unwrap_or_default(),
                timestamp(row.get(4).ok()),
                match row.get::<_, i64>(5).ok()? {
                    1 => "completed",
                    2 => "cancelled",
                    _ => "failed",
                },
            )
        };
        out.push(DownloadEntry {
            id: String::new(),
            tab_id: None,
            file_name,
            url,
            path: None,
            state: state.into(),
            received_bytes,
            total_bytes: None,
            progress: None,
            speed: None,
            can_resume: false,
            failure_reason: None,
            deleted: false,
            started_at,
            finished_at,
        });
    }
    Some(out)
}
