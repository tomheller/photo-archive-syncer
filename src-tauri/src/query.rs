//! Read-side queries for the UI. Grouping is a query, not stored data (plan §5):
//! section key = strftime(fmt, taken_at_utc + utc_offset_min*60), i.e. local time at capture.

use anyhow::{bail, Result};
use rusqlite::{params_from_iter, types::Value, Connection};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filter {
    pub favorites_only: bool,
    /// "photo" | "video"
    pub kind: Option<String>,
    pub has_location: bool,
    /// Show the trash instead of the library.
    pub trashed: bool,
    /// Hide anything that was seen in a chat (WhatsApp). Chat attribution arrives with M7; until then this matches nothing.
    pub hide_whatsapp: bool,
    /// Leave out memes, GIFs, stickers and screenshots (see `media_class`).
    pub hide_graphics: bool,
    /// A clean-up category (see `media_class::cleanup_predicate`): only items waiting for review in it.
    pub cleanup: Option<String>,
    /// Everyone in this list has to be in the photo (search).
    pub person_ids: Vec<i64>,
    /// Taken in this year / month (1-12), by the time on the clock where it was taken.
    pub year: Option<i32>,
    /// South, west, north, east in degrees: only items located inside (map view).
    pub bbox: Option<[f64; 4]>,
    pub month: Option<u32>,
    /// Day of the month (1-31); with `month`, "on this day".
    pub day: Option<u32>,
    /// Taken in a place with this name, region or country.
    pub place: Option<String>,
    /// Words that must appear in the file name.
    pub text: Vec<String>,
    pub source_id: Option<i64>,
    /// Collapse each open duplicate group into one entry (its recommended copy) and report the stack size.
    pub stack_duplicates: bool,
    /// Only this trip's items.
    pub trip_id: Option<i64>,
    /// With `trip_id`: leave out items attached by date alone (no GPS of their own).
    pub hide_inferred: bool,
    /// Only items this person appears in (see `faces`).
    pub person_id: Option<i64>,
    /// Items with all of these automatic tags.
    pub tags: Vec<String>,
    /// Only these items (content search results).
    pub only_ids: Vec<i64>,
    /// Only items in this album.
    pub album_id: Option<i64>,
    /// Only items seen in this chat.
    pub chat_id: Option<i64>,
    /// Only WhatsApp items with no chat yet.
    pub unsorted: bool,
    /// WhatsApp items "sent" or "received" by a phone's owner.
    pub direction: Option<String>,
    /// Only WhatsApp copies on this phone (combined with `direction`: sent or received on that phone).
    pub phone_id: Option<i64>,
}

impl Filter {
    /// A trip reads like a story, from its first day on; everything else is newest first.
    pub(crate) fn order(&self) -> (&'static str, &'static str) {
        if self.trip_id.is_some() { ("ASC", "taken_at_utc ASC, id ASC") } else { ("DESC", "taken_at_utc DESC, id DESC") }
    }

    pub(crate) fn where_clause(&self) -> (String, Vec<Value>) {
        let mut sql = String::from(if self.trashed { "trashed_at IS NOT NULL" } else { "trashed_at IS NULL" });
        let mut args = vec![];
        if self.favorites_only {
            sql.push_str(" AND is_favorite = 1");
        }
        if let Some(k) = self.kind.as_deref().filter(|k| *k == "photo" || *k == "video") {
            sql.push_str(" AND kind = ?");
            args.push(Value::Text(k.to_string()));
        }
        if self.has_location {
            sql.push_str(" AND lat IS NOT NULL");
        }
        // Items of a hidden chat only show inside that chat.
        if self.chat_id.is_none() {
            sql.push_str(&format!(" AND {}", crate::chats::not_hidden("assets")));
        }
        if self.hide_whatsapp {
            // Hide WhatsApp-only items. A photo that also exists as a camera original stays: it is not just a chat copy.
            sql.push_str(" AND NOT (EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = assets.id AND o.wa = 1) AND NOT EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = assets.id AND o.wa = 0))");
        }
        for pid in &self.person_ids {
            sql.push_str(&format!(" AND assets.id IN (SELECT asset_id FROM faces WHERE person_id = {})", *pid));
        }
        if let Some(y) = self.year {
            sql.push_str(&format!(" AND strftime('%Y', taken_at_utc + utc_offset_min * 60, 'unixepoch') = '{:04}'", y.clamp(1800, 2999)));
        }
        if let Some(m) = self.month {
            sql.push_str(&format!(" AND strftime('%m', taken_at_utc + utc_offset_min * 60, 'unixepoch') = '{:02}'", m.clamp(1, 12)));
        }
        if let Some([s, w, n, e]) = self.bbox {
            if [s, w, n, e].iter().all(|v| v.is_finite()) {
                sql.push_str(&format!(" AND lat BETWEEN {s} AND {n}"));
                // A box that crosses the date line has west > east.
                if w <= e { sql.push_str(&format!(" AND lon BETWEEN {w} AND {e}")); } else { sql.push_str(&format!(" AND (lon >= {w} OR lon <= {e})")); }
            } else { sql.push_str(" AND 0"); }
        }
        if let Some(d) = self.day {
            sql.push_str(&format!(" AND strftime('%d', taken_at_utc + utc_offset_min * 60, 'unixepoch') = '{:02}'", d.clamp(1, 31)));
        }
        if let Some(pl) = &self.place {
            sql.push_str(" AND (place = ? COLLATE NOCASE OR region = ? COLLATE NOCASE OR country = ? COLLATE NOCASE)");
            for _ in 0..3 { args.push(Value::Text(pl.clone())); }
        }
        for t in &self.text {
            sql.push_str(" AND path LIKE ? ESCAPE '\\'");
            args.push(Value::Text(format!("%{}%", t.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))));
        }
        if let Some(p) = self.cleanup.as_deref().and_then(crate::media_class::cleanup_predicate) {
            sql.push_str(&format!(" AND is_favorite = 0 AND class_locked = 0 AND ({p})"));
        }
        if self.hide_graphics {
            sql.push_str(" AND media_class IS NULL");
        }
        if self.stack_duplicates && !self.trashed {
            // Hide the other copies, but only while the recommended copy is still around to stand in for them.
            sql.push_str(
                " AND NOT EXISTS (SELECT 1 FROM dup_members m JOIN dup_groups g ON g.id = m.group_id
                   WHERE m.asset_id = assets.id AND m.is_primary = 0 AND g.status = 'open'
                     AND EXISTS (SELECT 1 FROM dup_members p JOIN assets pa ON pa.id = p.asset_id
                                 WHERE p.group_id = g.id AND p.is_primary = 1 AND pa.trashed_at IS NULL))",
            );
        }
        if let Some(trip) = self.trip_id {
            let inferred = if self.hide_inferred { " AND ta.inferred = 0" } else { "" };
            sql.push_str(&format!(" AND EXISTS (SELECT 1 FROM trip_assets ta WHERE ta.asset_id = assets.id AND ta.trip_id = {trip}{inferred})"));
        }
        if let Some(person) = self.person_id {
            sql.push_str(&format!(" AND assets.id IN (SELECT asset_id FROM faces WHERE person_id = {person})"));
        }
        for t in &self.tags {
            sql.push_str(" AND EXISTS (SELECT 1 FROM asset_tags tg WHERE tg.asset_id = assets.id AND tg.tag = ?)");
            args.push(Value::Text(t.clone()));
        }
        if !self.only_ids.is_empty() {
            sql.push_str(&format!(" AND assets.id IN ({})", self.only_ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")));
        }
        if let Some(al) = self.album_id {
            sql.push_str(&format!(" AND EXISTS (SELECT 1 FROM album_assets aa WHERE aa.asset_id = assets.id AND aa.album_id = {al})"));
        }
        if let Some(chat) = self.chat_id {
            sql.push_str(&format!(" AND EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = assets.id AND o.chat_id = {chat})"));
        }
        let dir = match self.direction.as_deref() { Some("sent") => " AND o.from_me = 1", Some("received") => " AND o.from_me = 0", _ => "" };
        if !dir.is_empty() || self.phone_id.is_some() {
            // One occurrence has to satisfy both: "received on Nora's phone" is not "received somewhere" plus "on her phone".
            let phone = self.phone_id.map(|p| format!(" AND o.source_id = {p}")).unwrap_or_default();
            sql.push_str(&format!(" AND EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = assets.id AND o.wa = 1{dir}{phone})"));
        }
        if self.unsorted {
            sql.push_str(" AND ");
            sql.push_str(crate::chats::UNSORTED_FILTER);
        }
        if let Some(src) = self.source_id {
            sql.push_str(" AND EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = assets.id AND o.source_id = ?)");
            args.push(Value::Integer(src));
        }
        (sql, args)
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub key: String,
    pub photos: i64,
    pub videos: i64,
    /// Index of this section's first item in the full, newest-first list: lets the UI fetch pages by range.
    pub offset_index: i64,
}

pub fn get_sections(conn: &Connection, granularity: &str, f: &Filter) -> Result<Vec<Section>> {
    let fmt = match granularity {
        "year" => "%Y",
        "month" => "%Y-%m",
        "day" => "%Y-%m-%d",
        g => bail!("unknown granularity {g:?}"),
    };
    let (wh, args) = f.where_clause();
    let (dir, _) = f.order();
    let sql = format!(
        "SELECT strftime('{fmt}', taken_at_utc + utc_offset_min * 60, 'unixepoch') AS k,
                SUM(kind = 'photo'), SUM(kind = 'video')
         FROM assets WHERE {wh} GROUP BY k ORDER BY k {dir}"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut offset = 0;
    let rows = stmt.query_map(params_from_iter(args), |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))?;
    let mut out = vec![];
    for row in rows {
        let (key, photos, videos) = row?;
        out.push(Section { key, photos, videos, offset_index: offset });
        offset += photos + videos;
    }
    Ok(out)
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: i64,
    pub kind: String,
    pub favorite: bool,
    pub has_thumb: bool,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub taken_at_utc: i64,
    pub utc_offset_min: i64,
    /// Set on the entry that stands for an open duplicate group (when stacking is on).
    pub stack_id: Option<i64>,
    /// Live copies in that group, including this one.
    pub stack_count: i64,
    /// In a trip view: attached by date, without a location of its own.
    pub inferred: bool,
    /// Has a copy from a WhatsApp folder, and the chat's name if known.
    pub whatsapp: bool,
    pub chat: Option<String>,
    /// One entry per WhatsApp copy: who sent or received it.
    pub wa_dirs: Vec<WaDir>,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct WaDir {
    /// "sent" | "received"
    pub direction: String,
    /// Whose phone; empty when not set.
    pub owner: Option<String>,
}

pub fn get_items(conn: &Connection, offset: i64, limit: i64, f: &Filter) -> Result<Vec<Item>> {
    let (wh, mut args) = f.where_clause();
    args.push(Value::Integer(limit.clamp(0, 5000)));
    args.push(Value::Integer(offset.max(0)));
    let stack_cols = if f.stack_duplicates && !f.trashed {
        "(SELECT g.id FROM dup_members m JOIN dup_groups g ON g.id = m.group_id
           WHERE m.asset_id = assets.id AND m.is_primary = 1 AND g.status = 'open'),
         (SELECT count(*) FROM dup_members m JOIN dup_groups g ON g.id = m.group_id
            JOIN dup_members m2 ON m2.group_id = g.id JOIN assets a2 ON a2.id = m2.asset_id AND a2.trashed_at IS NULL
           WHERE m.asset_id = assets.id AND m.is_primary = 1 AND g.status = 'open')"
    } else {
        "NULL, 0"
    };
    let (_, order) = f.order();
    let inferred_col = match f.trip_id {
        Some(t) => format!("coalesce((SELECT ta.inferred FROM trip_assets ta WHERE ta.asset_id = assets.id AND ta.trip_id = {t}), 0)"),
        None => "0".to_string(),
    };
    // Pick the page first, then look up the details: written as one query, the details are also worked out for every row skipped.
    let sql = format!(
        "SELECT id, kind, is_favorite, has_thumb, width, height, duration_ms, taken_at_utc, utc_offset_min, {stack_cols}, {inferred_col},
                EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = assets.id AND o.wa = 1),
                (SELECT coalesce(c.alias, c.display_name) FROM occurrences o JOIN chats c ON c.id = o.chat_id WHERE o.asset_id = assets.id ORDER BY o.id LIMIT 1),
                (SELECT group_concat(DISTINCT CASE o.from_me WHEN 1 THEN 'sent:' ELSE 'received:' END || replace(coalesce(s.owner, ''), ',', char(31))) FROM occurrences o JOIN sources s ON s.id = o.source_id WHERE o.asset_id = assets.id AND o.wa = 1 AND o.from_me IS NOT NULL)
         FROM assets WHERE id IN (SELECT id FROM assets WHERE {wh} ORDER BY {order} LIMIT ? OFFSET ?) ORDER BY {order}"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(args), |r| {
        Ok(Item {
            id: r.get(0)?,
            kind: r.get(1)?,
            favorite: r.get::<_, i64>(2)? != 0,
            has_thumb: r.get::<_, i64>(3)? != 0,
            width: r.get(4)?,
            height: r.get(5)?,
            duration_ms: r.get(6)?,
            taken_at_utc: r.get(7)?,
            utc_offset_min: r.get(8)?,
            stack_id: r.get(9)?,
            stack_count: r.get(10)?,
            inferred: r.get::<_, i64>(11)? != 0,
            whatsapp: r.get::<_, i64>(12)? != 0,
            chat: r.get(13)?,
            wa_dirs: r.get::<_, Option<String>>(14)?.map(|s| s.split(',').filter_map(|p| p.split_once(':')).map(|(d, o)| WaDir { direction: d.into(), owner: (!o.is_empty()).then(|| o.replace('\u{1f}', ",")) }).collect()).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Debug, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub year: i32,
    pub count: i64,
    pub sample: Vec<i64>,
}

/// Items taken on this month and day in earlier years, newest year first. `today` is (year, month, day) on the user's clock.
pub fn on_this_day(conn: &Connection, today: (i32, u32, u32)) -> Result<Vec<Memory>> {
    let (y, m, d) = today;
    let mut st = conn.prepare(
        "SELECT CAST(strftime('%Y', taken_at_utc + utc_offset_min * 60, 'unixepoch') AS INTEGER) AS yr, count(*)
         FROM assets WHERE trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = assets.id AND hc.hidden = 1) AND strftime('%m-%d', taken_at_utc + utc_offset_min * 60, 'unixepoch') = ?1
           AND CAST(strftime('%Y', taken_at_utc + utc_offset_min * 60, 'unixepoch') AS INTEGER) < ?2
           AND (media_class IS NULL OR class_locked = 1)
         GROUP BY yr ORDER BY yr DESC")?;
    let years: Vec<(i32, i64)> = st.query_map(rusqlite::params![format!("{m:02}-{d:02}"), y], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for (year, count) in years {
        let sample = conn
            .prepare("SELECT id FROM assets WHERE trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = assets.id AND hc.hidden = 1) AND has_thumb = 1 AND (media_class IS NULL OR class_locked = 1)
                      AND strftime('%Y-%m-%d', taken_at_utc + utc_offset_min * 60, 'unixepoch') = ?1 ORDER BY is_favorite DESC, taken_at_utc LIMIT 4")?
            .query_map([format!("{year:04}-{m:02}-{d:02}")], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        out.push(Memory { year, count, sample });
    }
    Ok(out)
}

#[derive(Debug, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cluster {
    pub lat: f64,
    pub lon: f64,
    pub count: i64,
    pub place: Option<String>,
    pub sample: i64,
    /// South, west, north, east of what is in this cluster, padded a little.
    pub bbox: [f64; 4],
}

/// Located items binned into `cell`-degree squares (about 11 km per 0.1). Each bin reports its centre of mass, a name and a picture.
pub fn map_clusters(conn: &Connection, cell: f64) -> Result<Vec<Cluster>> {
    let cell = cell.clamp(0.001, 30.0);
    let mut st = conn.prepare(
        "SELECT avg(lat), avg(lon), count(*), min(lat), max(lat), min(lon), max(lon),
                max(place), max(CASE WHEN has_thumb = 1 THEN id END)
         FROM assets WHERE lat IS NOT NULL AND lon IS NOT NULL AND trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = assets.id AND hc.hidden = 1)
         GROUP BY CAST(lat / ?1 + 1000000 AS INTEGER), CAST(lon / ?1 + 1000000 AS INTEGER)")?;
    let rows = st.query_map([cell], |r| {
        let pad = 0.0005_f64.max(cell * 0.02);
        Ok(Cluster {
            lat: r.get(0)?, lon: r.get(1)?, count: r.get(2)?, place: r.get(7)?, sample: r.get::<_, Option<i64>>(8)?.unwrap_or(0),
            bbox: [r.get::<_, f64>(3)? - pad, r.get::<_, f64>(5)? - pad, r.get::<_, f64>(4)? + pad, r.get::<_, f64>(6)? + pad],
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn count_items(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT count(*) FROM assets WHERE trashed_at IS NULL AND NOT EXISTS (SELECT 1 FROM occurrences ho JOIN chats hc ON hc.id = ho.chat_id WHERE ho.asset_id = assets.id AND hc.hidden = 1)", [], |r| r.get(0))?)
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Occurrence {
    pub source_kind: String,
    pub source_name: String,
    pub source_path: String,
    pub chat: Option<String>,
    pub chat_id: Option<i64>,
    pub whatsapp: bool,
    pub direction: Option<String>,
    pub owner: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    pub id: i64,
    pub kind: String,
    /// Path relative to `<library>/originals`.
    pub path: String,
    pub size_bytes: i64,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub taken_at_utc: i64,
    pub utc_offset_min: i64,
    pub taken_at_source: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    /// "Salzburg, Austria": where it was taken, by name.
    pub place: Option<String>,
    /// Albums this item is in.
    pub albums: Vec<AlbumRef>,
    /// Shooting details read from the original file (lens, exposure, ISO...); filled by the command, which knows the library.
    pub shooting: Vec<(String, String)>,
    pub favorite: bool,
    pub occurrences: Vec<Occurrence>,
    pub trip: Option<TripRef>,
    /// People recognised in this item.
    pub people: Vec<PersonInPhoto>,
    /// "gif" | "sticker" | "screenshot" | "meme"; none for an ordinary photo or video.
    pub media_class: Option<String>,
    /// Automatic tags (see `tagging`), most likely first.
    pub tags: Vec<String>,
    /// When there is no confident tag: the words the picture is closest to anyway (empty if it was never scanned).
    pub weak_tags: Vec<String>,
    /// Whether the picture has been through the tagging scan at all.
    pub scanned: bool,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PersonInPhoto {
    pub id: i64,
    pub name: Option<String>,
    pub face: crate::faces::FaceRef,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRef {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TripRef {
    pub id: i64,
    pub name: String,
}

pub fn get_detail(conn: &Connection, id: i64) -> Result<Detail> {
    let mut d = conn.query_row(
        "SELECT id, kind, path, size_bytes, width, height, duration_ms, taken_at_utc, utc_offset_min, taken_at_source,
                lat, lon, camera_make, camera_model, is_favorite, media_class,
                nullif(trim(coalesce(place, region, '') || CASE WHEN country IS NOT NULL AND coalesce(place, region) IS NOT NULL THEN ', ' ELSE '' END || coalesce(country, '')), '') FROM assets WHERE id = ?1",
        [id],
        |r| {
            Ok(Detail {
                id: r.get(0)?, kind: r.get(1)?, path: r.get(2)?, size_bytes: r.get(3)?, width: r.get(4)?, height: r.get(5)?,
                duration_ms: r.get(6)?, taken_at_utc: r.get(7)?, utc_offset_min: r.get(8)?, taken_at_source: r.get(9)?,
                lat: r.get(10)?, lon: r.get(11)?, camera_make: r.get(12)?, camera_model: r.get(13)?,
                favorite: r.get::<_, i64>(14)? != 0, occurrences: vec![], trip: None, people: vec![], media_class: r.get(15)?, place: r.get(16)?, albums: vec![], shooting: vec![], tags: vec![], weak_tags: vec![], scanned: false,
            })
        },
    )?;
    let mut stmt = conn.prepare(
        "SELECT s.kind, s.name, o.source_path, coalesce(c.alias, c.display_name), o.wa, CASE o.from_me WHEN 1 THEN 'sent' WHEN 0 THEN 'received' END, s.owner, o.chat_id FROM occurrences o JOIN sources s ON s.id = o.source_id
         LEFT JOIN chats c ON c.id = o.chat_id WHERE o.asset_id = ?1 ORDER BY o.id",
    )?;
    d.occurrences = stmt
        .query_map([id], |r| Ok(Occurrence { source_kind: r.get(0)?, source_name: r.get(1)?, source_path: r.get(2)?, chat: r.get(3)?, whatsapp: r.get::<_, i64>(4)? != 0, direction: r.get(5)?, owner: r.get(6)?, chat_id: r.get(7)? }))?
        .collect::<rusqlite::Result<_>>()?;
    d.albums = conn.prepare("SELECT a.id, a.name FROM album_assets aa JOIN albums a ON a.id = aa.album_id WHERE aa.asset_id = ?1 ORDER BY a.name COLLATE NOCASE")?
        .query_map([id], |r| Ok(AlbumRef { id: r.get(0)?, name: r.get(1)? }))?.collect::<rusqlite::Result<_>>()?;
    d.trip = crate::geo::trip_of(conn, id)?.map(|(id, name)| TripRef { id, name });
    d.people = crate::faces::people_in(conn, id)?;
    d.tags = conn.prepare("SELECT tag FROM asset_tags WHERE asset_id = ?1 ORDER BY score DESC")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    d.scanned = conn.query_row("SELECT count(*) FROM image_embeddings WHERE asset_id = ?1", [id], |r| r.get::<_, i64>(0))? > 0;
    if d.tags.is_empty() && d.scanned { d.weak_tags = crate::tagging::closest(conn, id, 3)?; }
    Ok(d)
}

/// Favorite is a property of the asset, so a merged duplicate keeps it if any member had it (plan 6.2).
pub fn set_favorite(conn: &Connection, ids: &[i64], favorite: bool) -> Result<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let marks = vec!["?"; ids.len()].join(",");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let mut args: Vec<Value> = vec![Value::Integer(favorite as i64), if favorite { Value::Integer(now) } else { Value::Null }];
    args.extend(ids.iter().map(|i| Value::Integer(*i)));
    Ok(conn.execute(&format!("UPDATE assets SET is_favorite = ?, favorited_at = ? WHERE id IN ({marks})"), params_from_iter(args))?)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn in_list(ids: &[i64]) -> (String, Vec<Value>) {
    // Written out rather than bound: SQLite allows about 32,000 parameters, and a full trash can hold more items than that.
    (ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(","), vec![])
}

/// "Delete" means move to the in-app trash (plan, principles): files stay on disk and the move is reversible.
pub fn set_trashed(conn: &Connection, ids: &[i64], trashed: bool) -> Result<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let (marks, mut args) = in_list(ids);
    args.insert(0, if trashed { Value::Integer(now()) } else { Value::Null });
    Ok(conn.execute(&format!("UPDATE assets SET trashed_at = ? WHERE id IN ({marks})"), params_from_iter(args))?)
}

#[derive(Debug, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrashStats {
    pub count: i64,
    pub bytes: i64,
}

/// Size of what a permanent delete would remove. `ids = None` means the whole trash. Only trashed items count.
pub fn trash_stats(conn: &Connection, ids: Option<&[i64]>) -> Result<TrashStats> {
    let (mut sql, args) = ("SELECT count(*), coalesce(sum(size_bytes), 0) FROM assets WHERE trashed_at IS NOT NULL".to_string(), match ids {
        Some(ids) => {
            let (marks, a) = in_list(ids);
            (marks, a)
        }
        None => (String::new(), vec![]),
    });
    if ids.is_some() {
        sql.push_str(&format!(" AND id IN ({})", args.0));
    }
    let (count, bytes) = conn.query_row(&sql, params_from_iter(args.1), |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(TrashStats { count, bytes })
}

/// Permanently remove trashed items: database rows, the stored file and its thumbnails.
/// Items that are not in the trash are never touched, whatever ids are passed.
pub fn delete_permanently(conn: &mut Connection, library: &std::path::Path, ids: &[i64]) -> Result<TrashStats> {
    let (marks, args) = in_list(ids);
    let rows: Vec<(i64, String, Vec<u8>, i64)> = {
        let mut stmt = conn.prepare(&format!("SELECT id, path, content_hash, size_bytes FROM assets WHERE trashed_at IS NOT NULL AND id IN ({marks})"))?;
        let r = stmt.query_map(params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        r.collect::<rusqlite::Result<_>>()?
    };
    let tx = conn.transaction()?;
    for (id, _, hash, _) in &rows {
        // Remember it, so the next sync does not bring it back. A merged duplicate is remembered as the copy that was kept.
        let kept = Some(crate::dedupe::kept_copy(&tx, *id)?).filter(|k| k != id);
        tx.execute("INSERT OR REPLACE INTO removed_assets (asset_id, content_hash, merged_into, removed_at) VALUES (?1, ?2, ?3, ?4)", rusqlite::params![id, hash, kept, now()])?;
        tx.execute("UPDATE removed_assets SET merged_into = ?2 WHERE merged_into = ?1", rusqlite::params![id, kept])?;
        if kept.is_none() {
            tx.execute(
                "INSERT OR IGNORE INTO removed_files (source_id, source_path, source_size, source_mtime)
                 SELECT source_id, source_path, source_size, source_mtime FROM occurrences WHERE asset_id = ?1",
                [id],
            )?;
        }
        tx.execute("DELETE FROM assets WHERE id = ?1", [id])?; // occurrences cascade
    }
    tx.commit()?;
    // Files go after the rows are gone, so a crash leaves orphan files (harmless) rather than rows pointing at nothing.
    for (_, path, hash, _) in &rows {
        let _ = std::fs::remove_file(library.join("originals").join(path));
        let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        let _ = std::fs::remove_file(crate::playback::cache_path(library, &hex));
        for size in crate::thumbs::SIZES {
            let _ = std::fs::remove_file(crate::thumbs::thumb_path(library, size, &hex));
        }
    }
    Ok(TrashStats { count: rows.len() as i64, bytes: rows.iter().map(|r| r.3).sum() })
}

/// Whether the library can be switched from folder `old` to `new`: always when it is empty, otherwise only if the originals
/// are already in `new`. Every path is relative to the library folder, so anything else would lose sight of all photos.
pub fn library_moved(conn: &Connection, old: &std::path::Path, new: &std::path::Path) -> Result<bool> {
    // A few dozen spread over the library are enough to tell; some files may be missing from both.
    let sample: Vec<String> = conn
        .prepare("SELECT path FROM assets WHERE id % max(1, (SELECT count(*) FROM assets) / 50) = 0 OR id = (SELECT max(id) FROM assets) LIMIT 100")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let found = |lib: &std::path::Path| sample.iter().filter(|p| lib.join("originals").join(p).is_file()).count();
    Ok(sample.is_empty() || (found(new) > 0 && found(new) >= found(old)))
}

/// How many permanently deleted items are remembered (and so left out of imports).
pub fn removed_count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT count(*) FROM removed_assets WHERE allowed = 0 AND merged_into IS NULL", [], |r| r.get(0))?)
}

/// Let permanently deleted items be imported again. Nothing comes back by itself: they return if a source still has them.
pub fn removed_allow(conn: &mut Connection) -> Result<usize> {
    let tx = conn.transaction()?;
    let n = tx.execute("UPDATE removed_assets SET allowed = 1 WHERE allowed = 0 AND merged_into IS NULL", [])?;
    tx.execute("DELETE FROM removed_files", [])?;
    tx.commit()?;
    Ok(n)
}

/// Remove items that have been in the trash longer than `days` (the UI promises 30).
pub fn purge_expired(conn: &mut Connection, library: &std::path::Path, days: i64) -> Result<TrashStats> {
    let cutoff = now() - days * 86_400;
    let ids: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT id FROM assets WHERE trashed_at IS NOT NULL AND trashed_at < ?1")?;
        let r = stmt.query_map([cutoff], |r| r.get(0))?;
        r.collect::<rusqlite::Result<_>>()?
    };
    if ids.is_empty() {
        return Ok(TrashStats::default());
    }
    delete_permanently(conn, library, &ids)
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: i64,
    pub kind: String,
    pub name: String,
    pub owner: Option<String>,
    pub items: i64,
}

pub fn list_sources(conn: &Connection) -> Result<Vec<SourceInfo>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.kind, s.name, s.owner,
                (SELECT count(DISTINCT o.asset_id) FROM occurrences o JOIN assets a ON a.id = o.asset_id
                 WHERE o.source_id = s.id AND a.trashed_at IS NULL)
         FROM sources s ORDER BY s.name",
    )?;
    let rows = stmt.query_map([], |r| Ok(SourceInfo { id: r.get(0)?, kind: r.get(1)?, name: r.get(2)?, owner: r.get(3)?, items: r.get(4)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn seed(conn: &Connection) {
        // (utc, offset, kind, fav): 23:30 UTC on 4 Mar at +02:00 is 5 Mar locally.
        let rows = [
            (1_709_595_000_i64, 120, "photo", 0), // 2024-03-05 01:30 local
            (1_709_500_000, 0, "video", 1),       // 2024-03-03
            (1_700_000_000, 0, "photo", 0),       // 2023-11-14
            (1_700_000_100, 0, "photo", 1),       // 2023-11-14
        ];
        for (i, (utc, off, kind, fav)) in rows.iter().enumerate() {
            conn.execute(
                "INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, utc_offset_min, taken_at_source, is_favorite, imported_at)
                 VALUES (?1, 'p', 1, ?2, ?3, ?4, 'exif', ?5, 0)",
                rusqlite::params![kind, vec![i as u8; 32], utc, off, fav],
            )
            .unwrap();
        }
    }

    #[test]
    fn map_clusters_bin_and_bbox_filters() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        conn.execute_batch("UPDATE assets SET lat = 52.5, lon = 13.4 WHERE id IN (1, 2); UPDATE assets SET lat = 48.2, lon = 16.4 WHERE id = 3;").unwrap();
        let c = map_clusters(&conn, 1.0).unwrap();
        assert_eq!(c.len(), 2);
        let berlin = c.iter().find(|c| c.count == 2).unwrap();
        let f = Filter { bbox: Some(berlin.bbox), ..Default::default() };
        assert_eq!(get_items(&conn, 0, 10, &f).unwrap().len(), 2);
    }

    #[test]
    fn on_this_day_lists_earlier_years_only() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        // Two items on 14 Nov 2023; asking on 14 Nov 2024 finds them, asking on 14 Nov 2023 finds nothing.
        let m = on_this_day(&conn, (2024, 11, 14)).unwrap();
        assert_eq!((m.len(), m[0].year, m[0].count), (1, 2023, 2));
        assert!(on_this_day(&conn, (2023, 11, 14)).unwrap().is_empty());
        let f = Filter { month: Some(11), day: Some(14), ..Default::default() };
        assert_eq!(get_items(&conn, 0, 10, &f).unwrap().len(), 2);
    }

    #[test]
    fn sections_group_by_local_time_with_offsets() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        let day = get_sections(&conn, "day", &Filter::default()).unwrap();
        let keys: Vec<_> = day.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["2024-03-05", "2024-03-03", "2023-11-14"]);
        assert_eq!(day.iter().map(|s| s.offset_index).collect::<Vec<_>>(), [0, 1, 2]);
        let year = get_sections(&conn, "year", &Filter::default()).unwrap();
        assert_eq!((year[0].key.as_str(), year[0].photos, year[0].videos), ("2024", 1, 1));
        assert_eq!(year[1].offset_index, 2);
        assert!(get_sections(&conn, "decade", &Filter::default()).is_err());
    }

    /// Without the right index each of these walked every WhatsApp copy or sorted the whole library, for every page.
    #[test]
    fn a_page_uses_the_indexes_made_for_it() {
        let c = crate::db::open_in_memory().unwrap();
        let plan = |sql: &str| -> String {
            let mut st = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let rows = st.query_map([], |r| r.get::<_, String>(3)).unwrap().map(|r| r.unwrap()).collect::<Vec<_>>();
            rows.join("; ")
        };
        let wa = plan("SELECT EXISTS (SELECT 1 FROM occurrences o WHERE o.asset_id = assets.id AND o.wa = 1) FROM assets");
        assert!(wa.contains("idx_occ_asset_wa"), "{wa}");
        let page = plan(&format!("SELECT id FROM assets WHERE {} ORDER BY {} LIMIT 256", Filter::default().where_clause().0, Filter::default().order().1));
        assert!(page.contains("idx_assets_live") && !page.contains("TEMP B-TREE"), "{page}");
    }

    #[test]
    fn items_are_newest_first_and_page_consistently_with_sections() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        let all = get_items(&conn, 0, 10, &Filter::default()).unwrap();
        assert!(all.windows(2).all(|w| w[0].taken_at_utc >= w[1].taken_at_utc));
        let page = get_items(&conn, 2, 2, &Filter::default()).unwrap();
        assert_eq!(page.iter().map(|i| i.id).collect::<Vec<_>>(), all[2..].iter().map(|i| i.id).collect::<Vec<_>>());
    }

    #[test]
    fn filters_apply_to_sections_and_items() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        let fav = Filter { favorites_only: true, ..Default::default() };
        assert_eq!(get_items(&conn, 0, 10, &fav).unwrap().len(), 2);
        let vids = Filter { kind: Some("video".into()), ..Default::default() };
        assert_eq!(get_sections(&conn, "year", &vids).unwrap().len(), 1);
        conn.execute("UPDATE assets SET trashed_at = 1 WHERE id = 1", []).unwrap();
        assert_eq!(count_items(&conn).unwrap(), 3);
    }

    #[test]
    fn favorite_and_detail_roundtrip() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        conn.execute("INSERT INTO sources (kind, name) VALUES ('folder', '/photos')", []).unwrap();
        conn.execute(
            "INSERT INTO occurrences (asset_id, source_id, source_path, source_size, source_mtime, seen_at) VALUES (1, 1, '/photos/a.jpg', 1, 1, 0)",
            [],
        )
        .unwrap();
        assert_eq!(set_favorite(&conn, &[1, 3], true).unwrap(), 2);
        let d = get_detail(&conn, 1).unwrap();
        assert!(d.favorite);
        assert_eq!(d.occurrences, vec![Occurrence { source_kind: "folder".into(), source_name: "/photos".into(), source_path: "/photos/a.jpg".into(), chat: None, chat_id: None, whatsapp: false, direction: None, owner: None }]);
        set_favorite(&conn, &[1], false).unwrap();
        assert!(!get_detail(&conn, 1).unwrap().favorite);
        assert_eq!(set_favorite(&conn, &[], true).unwrap(), 0);
        assert!(get_detail(&conn, 999).is_err());
    }

    #[test]
    fn hundred_thousand_rows_stay_fast() {
        let conn = db::open_in_memory().unwrap();
        let tx = conn.unchecked_transaction().unwrap();
        {
            let mut st = tx
                .prepare("INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, utc_offset_min, taken_at_source, imported_at)
                          VALUES ('photo','p',1,?1,?2,60,'exif',0)")
                .unwrap();
            for i in 0..100_000_i64 {
                let mut h = [0u8; 32];
                h[..8].copy_from_slice(&i.to_le_bytes());
                st.execute(rusqlite::params![h.as_slice(), 1_500_000_000 + i * 900]).unwrap();
            }
        }
        tx.commit().unwrap();
        let t = std::time::Instant::now();
        let days = get_sections(&conn, "day", &Filter::default()).unwrap();
        let sec_ms = t.elapsed().as_millis();
        let t = std::time::Instant::now();
        let page = get_items(&conn, 90_000, 500, &Filter::default()).unwrap();
        let page_ms = t.elapsed().as_millis();
        assert_eq!(page.len(), 500);
        assert!(days.len() > 1000);
        // Debug build, generous bounds: this guards against accidental full-table-scan-per-row regressions.
        assert!(sec_ms < 1500, "sections took {sec_ms} ms");
        assert!(page_ms < 1500, "deep page took {page_ms} ms");
        eprintln!("100k rows: sections(day) {sec_ms} ms, deep page {page_ms} ms");
    }

    #[test]
    fn trash_hides_from_library_and_restores() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        assert_eq!(set_trashed(&conn, &[1, 2], true).unwrap(), 2);
        assert_eq!(get_items(&conn, 0, 10, &Filter::default()).unwrap().len(), 2);
        let trash = Filter { trashed: true, ..Default::default() };
        assert_eq!(get_items(&conn, 0, 10, &trash).unwrap().len(), 2);
        assert_eq!(get_sections(&conn, "year", &trash).unwrap().iter().map(|s| s.photos + s.videos).sum::<i64>(), 2);
        set_trashed(&conn, &[1], false).unwrap();
        assert_eq!(get_items(&conn, 0, 10, &trash).unwrap().len(), 1);
        assert_eq!(set_trashed(&conn, &[], true).unwrap(), 0);
    }

    fn with_files(conn: &mut Connection, lib: &std::path::Path) {
        for (i, rel) in ["2024/03/a.jpg", "2024/03/b.jpg"].iter().enumerate() {
            let hash = vec![i as u8 + 1; 32];
            conn.execute(
                "INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, utc_offset_min, taken_at_source, imported_at)
                 VALUES ('photo', ?1, 100, ?2, 1, 0, 'exif', 0)",
                rusqlite::params![rel, hash],
            )
            .unwrap();
            let f = lib.join("originals").join(rel);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(&f, b"x").unwrap();
            let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
            for size in crate::thumbs::SIZES {
                let t = crate::thumbs::thumb_path(lib, size, &hex);
                std::fs::create_dir_all(t.parent().unwrap()).unwrap();
                std::fs::write(t, b"t").unwrap();
            }
        }
        conn.execute("INSERT INTO sources (kind, name) VALUES ('folder', 'f')", []).unwrap();
        conn.execute("INSERT INTO occurrences (asset_id, source_id, source_path, source_size, source_mtime, seen_at) VALUES (1,1,'/f/a',1,1,0)", []).unwrap();
    }

    #[test]
    fn permanent_delete_only_touches_trashed_items() {
        let lib = tempfile::TempDir::new().unwrap();
        let mut conn = db::open_in_memory().unwrap();
        with_files(&mut conn, lib.path());
        // asset 1 trashed, asset 2 is NOT; asking to delete both must only remove 1
        set_trashed(&conn, &[1], true).unwrap();
        assert_eq!(trash_stats(&conn, Some(&[1, 2])).unwrap(), TrashStats { count: 1, bytes: 100 });
        let r = delete_permanently(&mut conn, lib.path(), &[1, 2]).unwrap();
        assert_eq!(r, TrashStats { count: 1, bytes: 100 });
        assert!(!lib.path().join("originals/2024/03/a.jpg").exists());
        assert!(lib.path().join("originals/2024/03/b.jpg").exists(), "untrashed file must survive");
        let left: i64 = conn.query_row("SELECT count(*) FROM assets", [], |r| r.get(0)).unwrap();
        let occ: i64 = conn.query_row("SELECT count(*) FROM occurrences", [], |r| r.get(0)).unwrap();
        assert_eq!((left, occ), (1, 0), "occurrences cascade with the asset");
        let hex1 = "01".repeat(32);
        assert!(!crate::thumbs::thumb_path(lib.path(), 256, &hex1).exists());
        assert!(crate::thumbs::thumb_path(lib.path(), 256, &"02".repeat(32)).exists());
    }

    #[test]
    fn purge_respects_retention() {
        let lib = tempfile::TempDir::new().unwrap();
        let mut conn = db::open_in_memory().unwrap();
        with_files(&mut conn, lib.path());
        let day = 86_400;
        conn.execute("UPDATE assets SET trashed_at = ?1 WHERE id = 1", [now() - 31 * day]).unwrap(); // expired
        conn.execute("UPDATE assets SET trashed_at = ?1 WHERE id = 2", [now() - 29 * day]).unwrap(); // still recoverable
        let r = purge_expired(&mut conn, lib.path(), 30).unwrap();
        assert_eq!(r.count, 1);
        assert_eq!(trash_stats(&conn, None).unwrap().count, 1);
        assert_eq!(purge_expired(&mut conn, lib.path(), 30).unwrap(), TrashStats::default());
    }

    #[test]
    fn source_and_chat_filters() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn);
        conn.execute("INSERT INTO sources (kind, name) VALUES ('folder', 'a'), ('phone', 'b')", []).unwrap();
        conn.execute("INSERT INTO chats (display_name) VALUES ('Family')", []).unwrap();
        conn.execute("INSERT INTO occurrences (asset_id, source_id, source_path, source_size, source_mtime, seen_at) VALUES (1,1,'x',1,1,0)", []).unwrap();
        conn.execute("INSERT INTO occurrences (asset_id, source_id, source_path, source_size, source_mtime, seen_at, chat_id, wa) VALUES (2,2,'/WhatsApp/Media/y',1,1,0,1,1)", []).unwrap();
        let by_src = Filter { source_id: Some(2), ..Default::default() };
        assert_eq!(get_items(&conn, 0, 10, &by_src).unwrap().iter().map(|i| i.id).collect::<Vec<_>>(), [2]);
        let hide = Filter { hide_whatsapp: true, ..Default::default() };
        assert_eq!(get_items(&conn, 0, 10, &hide).unwrap().len(), 3, "the chat-attributed item is hidden");
        // combined with another filter the argument order must still line up
        let both = Filter { kind: Some("photo".into()), source_id: Some(1), ..Default::default() };
        assert_eq!(get_items(&conn, 0, 10, &both).unwrap().iter().map(|i| i.id).collect::<Vec<_>>(), [1]);
        let srcs = list_sources(&conn).unwrap();
        assert_eq!(srcs.iter().map(|s| s.items).collect::<Vec<_>>(), [1, 1]);
    }

    #[test]
    fn open_duplicate_groups_collapse_into_one_stack() {
        let conn = db::open_in_memory().unwrap();
        seed(&conn); // assets 1..=4, newest first: 1, 2, 3(older), 4
        conn.execute("INSERT INTO dup_groups (id, tier, status, created_at) VALUES (1,'very','open',0)", []).unwrap();
        // asset 4 is the recommended copy, 3 and 1 are the other copies
        conn.execute("INSERT INTO dup_members (group_id, asset_id, is_primary) VALUES (1,4,1),(1,3,0),(1,1,0)", []).unwrap();
        let plain = Filter::default();
        let stacked = Filter { stack_duplicates: true, ..Default::default() };

        assert_eq!(get_items(&conn, 0, 10, &plain).unwrap().len(), 4, "without stacking nothing is hidden");
        assert!(get_items(&conn, 0, 10, &plain).unwrap().iter().all(|i| i.stack_id.is_none()));

        let items = get_items(&conn, 0, 10, &stacked).unwrap();
        assert_eq!(items.iter().map(|i| i.id).collect::<Vec<_>>(), [2, 4], "copies 1 and 3 fold into the stack at 4");
        let top = items.iter().find(|i| i.id == 4).unwrap();
        assert_eq!((top.stack_id, top.stack_count), (Some(1), 3));
        assert!(items.iter().find(|i| i.id == 2).unwrap().stack_id.is_none());
        // sections count what the grid shows, so scrolling positions line up
        let total: i64 = get_sections(&conn, "year", &stacked).unwrap().iter().map(|s| s.photos + s.videos).sum();
        assert_eq!(total, 2);

        // trashing one copy shrinks the stack; trashing the stand-in dissolves it
        conn.execute("UPDATE assets SET trashed_at = 1 WHERE id = 3", []).unwrap();
        let items = get_items(&conn, 0, 10, &stacked).unwrap();
        assert_eq!(items.iter().find(|i| i.id == 4).unwrap().stack_count, 2);
        conn.execute("UPDATE assets SET trashed_at = 1 WHERE id = 4", []).unwrap();
        assert_eq!(get_items(&conn, 0, 10, &stacked).unwrap().iter().map(|i| i.id).collect::<Vec<_>>(), [1, 2]);
        conn.execute("UPDATE assets SET trashed_at = NULL", []).unwrap();

        // once resolved, the copies are ordinary tiles again
        conn.execute("UPDATE dup_groups SET status = 'dismissed' WHERE id = 1", []).unwrap();
        assert_eq!(get_items(&conn, 0, 10, &stacked).unwrap().len(), 4);
        // and the trash never stacks
        conn.execute("UPDATE dup_groups SET status = 'open' WHERE id = 1", []).unwrap();
        conn.execute("UPDATE assets SET trashed_at = 1", []).unwrap();
        let trash = Filter { trashed: true, stack_duplicates: true, ..Default::default() };
        assert_eq!(get_items(&conn, 0, 10, &trash).unwrap().len(), 4);
    }

    #[test]
    fn the_library_can_only_move_to_where_the_files_are() {
        let (old, new) = (tempfile::TempDir::new().unwrap(), tempfile::TempDir::new().unwrap());
        let mut conn = db::open_in_memory().unwrap();
        assert!(library_moved(&conn, old.path(), new.path()).unwrap(), "an empty library can go anywhere");
        with_files(&mut conn, old.path());
        assert!(!library_moved(&conn, old.path(), new.path()).unwrap());
        for p in conn.prepare("SELECT path FROM assets").unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().map(|r| r.unwrap()) {
            let to = new.path().join("originals").join(&p);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            let _ = std::fs::copy(old.path().join("originals").join(&p), to);
        }
        assert!(library_moved(&conn, old.path(), new.path()).unwrap());
    }

    #[test]
    fn very_large_selections_work() {
        let mut conn = db::open_in_memory().unwrap();
        seed(&conn);
        let ids: Vec<i64> = (1..=60_000).collect();
        assert!(set_trashed(&conn, &ids, true).unwrap() > 0);
        assert!(delete_permanently(&mut conn, std::path::Path::new("/nonexistent"), &ids).unwrap().count > 0);
    }
}
