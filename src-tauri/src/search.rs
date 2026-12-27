//! "2019 Nora Salzburg": turns what was typed into a library filter, and says how it was understood.
//!
//! Each word (or run of up to three) is tried against the things the library knows by name: people, places, chats,
//! trips; then years, months and a few plain words ("videos", "favorites"). Whatever matches nothing is looked for in
//! file names. Everything found must match (AND), so adding a word only ever narrows the result.

use crate::query::Filter;
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;

#[derive(Debug, Serialize, PartialEq, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Chip {
    /// "person" | "place" | "chat" | "trip" | "year" | "month" | "kind" | "favorites" | "text"
    pub kind: &'static str,
    pub label: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Interpretation {
    pub filter: Filter,
    pub chips: Vec<Chip>,
}

impl serde::Serialize for Filter {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        // Only what the page needs to pass straight back to get_sections / get_items.
        let mut m = s.serialize_map(None)?;
        if let Some(k) = &self.kind { m.serialize_entry("kind", k)?; }
        if self.favorites_only { m.serialize_entry("favoritesOnly", &true)?; }
        if let Some(v) = self.chat_id { m.serialize_entry("chatId", &v)?; }
        if let Some(v) = self.trip_id { m.serialize_entry("tripId", &v)?; }
        if !self.person_ids.is_empty() { m.serialize_entry("personIds", &self.person_ids)?; }
        if let Some(v) = self.year { m.serialize_entry("year", &v)?; }
        if let Some(v) = self.month { m.serialize_entry("month", &v)?; }
        if !self.tags.is_empty() { m.serialize_entry("tags", &self.tags)?; }
        if !self.only_ids.is_empty() { m.serialize_entry("onlyIds", &self.only_ids)?; }
        if let Some(v) = &self.bbox { m.serialize_entry("bbox", v)?; }
        if let Some(v) = self.day { m.serialize_entry("day", &v)?; }
        if let Some(v) = &self.place { m.serialize_entry("place", v)?; }
        if !self.text.is_empty() { m.serialize_entry("text", &self.text)?; }
        m.end()
    }
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

fn rows(conn: &Connection, sql: &str) -> Result<Vec<(i64, String)>> {
    Ok(conn.prepare(sql)?.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

const KEYS: [&str; 18] = ["tag", "chat", "person", "who", "place", "trip", "year", "month", "type", "kind", "is", "name", "file", "in", "tags", "people", "with", "has"];

/// Splits `key:value` terms out of a query. Accepts `tag:beach`, `tag: beach`, `chat:"Family trip"` and a leading
/// "in" (`in chat:Family`). Returns the terms and what is left of the query.
fn split_operators(query: &str) -> (Vec<(String, String)>, String) {
    let mut toks: Vec<String> = vec![];
    let (mut cur, mut quoted, mut had) = (String::new(), false, false);
    for ch in query.chars() {
        match ch {
            '"' => { quoted = !quoted; had = true; }
            c if c.is_whitespace() && !quoted => { if had || !cur.is_empty() { toks.push(std::mem::take(&mut cur)); had = false; } }
            c => cur.push(c),
        }
    }
    if had || !cur.is_empty() { toks.push(cur); }
    let key_of = |t: &str| t.split_once(':').map(|(k, _)| k.to_lowercase()).filter(|k| KEYS.contains(&k.as_str()));
    let (mut ops, mut rest) = (vec![], vec![]);
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        if t.eq_ignore_ascii_case("in") && toks.get(i + 1).is_some_and(|n| key_of(n).is_some_and(|k| k != "in")) { i += 1; continue; }
        if let Some(k) = key_of(t) {
            let mut v = t.split_once(':').map(|x| x.1).unwrap_or("").trim().to_string();
            if v.is_empty() && toks.get(i + 1).is_some_and(|n| key_of(n).is_none()) { i += 1; v = toks[i].trim().to_string(); }
            if !v.is_empty() { ops.push((k, v)); i += 1; continue; }
        }
        rest.push(if t.contains(' ') { format!("\"{t}\"") } else { t.clone() });
        i += 1;
    }
    (ops, rest.join(" "))
}

fn pick<'a>(items: &'a [(i64, String)], v: &str) -> Option<&'a (i64, String)> {
    let v = v.to_lowercase();
    items.iter().find(|(_, n)| n.to_lowercase() == v).or_else(|| items.iter().find(|(_, n)| n.to_lowercase().contains(&v)))
}

pub fn interpret(conn: &Connection, query: &str) -> Result<Interpretation> {
    let (ops, query) = split_operators(query);
    let query = query.as_str();
    let words: Vec<String> = query.split_whitespace().map(|w| w.trim_matches(|c: char| c == ',' || c == '"').to_string()).filter(|w| !w.is_empty()).collect();
    let low: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let people = rows(conn, "SELECT id, name FROM people WHERE name IS NOT NULL AND name <> '' AND hidden = 0")?;
    let chats = rows(conn, "SELECT id, coalesce(nullif(alias, ''), display_name) FROM chats WHERE hidden = 0")?;
    let hidden_chats = rows(conn, "SELECT id, coalesce(nullif(alias, ''), display_name) FROM chats WHERE hidden = 1")?;
    let trips = rows(conn, "SELECT id, name FROM trips")?;
    let places: Vec<String> = conn
        .prepare("SELECT DISTINCT place FROM assets WHERE place IS NOT NULL UNION SELECT DISTINCT region FROM assets WHERE region IS NOT NULL UNION SELECT DISTINCT country FROM assets WHERE country IS NOT NULL")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<_>>()?;

    let mut f = Filter::default();
    let mut chips = vec![];
    let cap = |s: &str| s[..1].to_uppercase() + &s[1..];
    for (k, v) in &ops {
        let miss = |what: &str| Chip { kind: "text", label: format!("No {what} “{v}”") };
        match k.as_str() {
            "tag" | "tags" | "has" => {
                let t = crate::tagging::tag_for_word(v).map(String::from).unwrap_or_else(|| v.to_lowercase());
                if crate::tagging::tag_for_word(v).is_none() { chips.push(miss("tag")); } else { chips.push(Chip { kind: "tag", label: cap(&t) }); }
                if !f.tags.contains(&t) { f.tags.push(t); }
            }
            "chat" | "in" => match pick(&chats, v) {
                Some((id, n)) => { f.chat_id = Some(*id); chips.push(Chip { kind: "chat", label: n.clone() }); }
                None => {
                    f.chat_id = Some(-1);
                    // A hidden chat is left out of search on purpose; say so rather than "no such chat".
                    chips.push(match pick(&hidden_chats, v) { Some((_, n)) => Chip { kind: "text", label: format!("“{n}” is a hidden chat") }, None => miss("chat") });
                }
            },
            "person" | "who" | "people" | "with" => match pick(&people, v) {
                Some((id, n)) => { if !f.person_ids.contains(id) { f.person_ids.push(*id); } chips.push(Chip { kind: "person", label: n.clone() }); }
                None => { f.person_ids.push(-1); chips.push(miss("person")); }
            },
            "trip" => match pick(&trips, v) {
                Some((id, n)) => { f.trip_id = Some(*id); chips.push(Chip { kind: "trip", label: n.clone() }); }
                None => { f.trip_id = Some(-1); chips.push(miss("trip")); }
            },
            "place" => {
                let lv = v.to_lowercase();
                match places.iter().find(|p| p.to_lowercase() == lv).or_else(|| places.iter().find(|p| p.to_lowercase().contains(&lv))) {
                    Some(p) => { f.place = Some(p.clone()); chips.push(Chip { kind: "place", label: p.clone() }); }
                    None => { f.place = Some(v.clone()); chips.push(miss("place")); }
                }
            }
            "year" => match v.parse::<i32>() {
                Ok(y) if (1900..=2099).contains(&y) => { f.year = Some(y); chips.push(Chip { kind: "year", label: y.to_string() }); }
                _ => { f.year = Some(0); chips.push(miss("year")); }
            },
            "month" => {
                let lv = v.to_lowercase();
                let m = lv.parse::<usize>().ok().filter(|m| (1..=12).contains(m)).or_else(|| MONTHS.iter().position(|m| *m == lv || (lv.len() >= 3 && m.starts_with(&lv))).map(|m| m + 1));
                match m { Some(m) => { f.month = Some(m as u32); chips.push(Chip { kind: "month", label: cap(MONTHS[m - 1]) }); } None => { f.month = Some(0); chips.push(miss("month")); } }
            }
            "type" | "kind" => match v.to_lowercase().trim_end_matches('s') {
                "video" => { f.kind = Some("video".into()); chips.push(Chip { kind: "kind", label: "Videos".into() }); }
                "photo" | "picture" | "image" => { f.kind = Some("photo".into()); chips.push(Chip { kind: "kind", label: "Photos".into() }); }
                _ => chips.push(miss("type")),
            },
            "is" => match v.to_lowercase().as_str() {
                "favorite" | "favourite" | "favorites" | "favourites" => { f.favorites_only = true; chips.push(Chip { kind: "favorites", label: "Favorites".into() }); }
                "video" => { f.kind = Some("video".into()); chips.push(Chip { kind: "kind", label: "Videos".into() }); }
                "photo" => { f.kind = Some("photo".into()); chips.push(Chip { kind: "kind", label: "Photos".into() }); }
                _ => chips.push(miss("filter")),
            },
            _ => { f.text.push(v.clone()); chips.push(Chip { kind: "text", label: v.clone() }); } // name / file
        }
    }
    let mut i = 0;
    'next: while i < low.len() {
        for len in (1..=3.min(low.len() - i)).rev() {
            let phrase = low[i..i + len].join(" ");
            let label = words[i..i + len].join(" ");
            // people: the whole name, or a first name on its own
            if let Some((id, name)) = people.iter().find(|(_, n)| n.to_lowercase() == phrase || (len == 1 && phrase.len() >= 3 && n.to_lowercase().split(' ').next() == Some(phrase.as_str()))) {
                if !f.person_ids.contains(id) {
                    f.person_ids.push(*id);
                    chips.push(Chip { kind: "person", label: name.clone() });
                }
                i += len;
                continue 'next;
            }
            if f.place.is_none() {
                if let Some(p) = places.iter().find(|p| p.to_lowercase() == phrase) {
                    f.place = Some(p.clone());
                    chips.push(Chip { kind: "place", label: p.clone() });
                    i += len;
                    continue 'next;
                }
            }
            if f.chat_id.is_none() {
                if let Some((id, name)) = chats.iter().find(|(_, n)| n.to_lowercase() == phrase || (phrase.len() >= 4 && n.to_lowercase().contains(&phrase))) {
                    f.chat_id = Some(*id);
                    chips.push(Chip { kind: "chat", label: name.clone() });
                    i += len;
                    continue 'next;
                }
            }
            if f.trip_id.is_none() && phrase.len() >= 4 {
                if let Some((id, name)) = trips.iter().find(|(_, n)| n.to_lowercase() == phrase) {
                    f.trip_id = Some(*id);
                    chips.push(Chip { kind: "trip", label: name.clone() });
                    i += len;
                    continue 'next;
                }
            }
            if len == 1 {
                let w = phrase.as_str();
                if f.year.is_none() && w.len() == 4 && w.parse::<i32>().is_ok_and(|y| (1900..=2099).contains(&y)) {
                    f.year = w.parse().ok();
                    chips.push(Chip { kind: "year", label: w.into() });
                    i += 1;
                    continue 'next;
                }
                if f.month.is_none() {
                    if let Some(m) = MONTHS.iter().position(|m| *m == w || (w.len() >= 3 && m.starts_with(w) && w != "mar" && w != "may" || *m == w)) {
                        f.month = Some(m as u32 + 1);
                        chips.push(Chip { kind: "month", label: MONTHS[m][..1].to_uppercase() + &MONTHS[m][1..] });
                        i += 1;
                        continue 'next;
                    }
                }
                match w {
                    "video" | "videos" => { f.kind = Some("video".into()); chips.push(Chip { kind: "kind", label: "Videos".into() }); i += 1; continue 'next; }
                    "photo" | "photos" | "picture" | "pictures" | "pics" => { f.kind = Some("photo".into()); chips.push(Chip { kind: "kind", label: "Photos".into() }); i += 1; continue 'next; }
                    "favorite" | "favorites" | "favourite" | "favourites" => { f.favorites_only = true; chips.push(Chip { kind: "favorites", label: "Favorites".into() }); i += 1; continue 'next; }
                    _ => {}
                }
            }
            let _ = label;
        }
        if let Some(tag) = crate::tagging::tag_for_word(&words[i]) {
            // The same tag twice narrows nothing; it must not fall through to a file name search either.
            if !f.tags.iter().any(|t| t == tag) {
                f.tags.push(tag.to_string());
                chips.push(Chip { kind: "tag", label: tag[..1].to_uppercase() + &tag[1..] });
            }
            i += 1;
            continue 'next;
        }
        f.text.push(words[i].clone());
        chips.push(Chip { kind: "text", label: words[i].clone() });
        i += 1;
    }
    Ok(Interpretation { filter: f, chips })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::get_items;
    use rusqlite::params;

    #[test]
    fn understands_names_places_years_and_leaves_the_rest_to_file_names() {
        let c = crate::db::open_in_memory().unwrap();
        c.execute("INSERT INTO people (id, name, created_at) VALUES (1, 'Nora Huber', 1), (2, 'Alex', 1), (3, NULL, 1)", []).unwrap();
        c.execute("INSERT INTO chats (id, display_name, is_group) VALUES (1, 'Hiking Tirol', 1)", []).unwrap();
        let ins = |c: &Connection, path: &str, t: i64, place: Option<&str>| {
            c.execute("INSERT INTO assets (kind, path, size_bytes, content_hash, taken_at_utc, taken_at_source, imported_at, place, region, country) VALUES ('photo', ?1, 1, randomblob(8), ?2, 'exif', 1, ?3, NULL, ?4)", params![path, t, place, place.map(|_| "Austria")]).unwrap();
            c.last_insert_rowid()
        };
        let a = ins(&c, "2019/07/IMG-promenade.jpg", 1_562_000_000, Some("Salzburg")); // July 2019
        let b = ins(&c, "2019/12/IMG-1.jpg", 1_575_200_000, Some("Salzburg")); // Dec 2019
        let d = ins(&c, "2020/07/IMG-2.jpg", 1_593_600_000, None);
        for (asset, who) in [(a, 1), (b, 1), (d, 2)] {
            c.execute("INSERT INTO faces (asset_id, person_id, x, y, w, h, img_w, img_h, score, embedding) VALUES (?1, ?2, 0, 0, 1, 1, 10, 10, 1, x'00')", params![asset, who]).unwrap();
        }
        let ids = |q: &str| -> Vec<i64> {
            let i = interpret(&c, q).unwrap();
            let mut v: Vec<i64> = get_items(&c, 0, 50, &i.filter).unwrap().iter().map(|x| x.id).collect();
            v.sort();
            v
        };
        let i = interpret(&c, "nora 2019 salzburg july").unwrap();
        assert_eq!(i.chips.iter().map(|c| c.kind).collect::<Vec<_>>(), ["person", "year", "place", "month"], "{:?}", i.chips);
        assert_eq!(ids("nora 2019 salzburg july"), [a]);
        assert_eq!(ids("2019"), [a, b]);
        assert_eq!(ids("Nora Huber"), [a, b]); // full name
        assert_eq!(ids("alex"), [d]);
        assert_eq!(ids("promenade"), [a], "unmatched words search file names");
        assert_eq!(ids("salzburg promenade"), [a]);
        assert_eq!(ids("nobody"), Vec::<i64>::new());
        // explicit operators
        let kinds = |q: &str| interpret(&c, q).unwrap().chips.iter().map(|c| (c.kind, c.label.clone())).collect::<Vec<_>>();
        assert_eq!(kinds("in chat:Hiking"), [("chat", "Hiking Tirol".to_string())]);
        assert_eq!(kinds("chat: \"hiking tirol\" year:2019")[1], ("year", "2019".to_string()));
        assert_eq!(kinds("tag: beach")[0], ("tag", "Beach".to_string()));
        assert_eq!(ids("year:2019 place:salzburg"), [a, b]);
        assert_eq!(ids("person:alex"), [d]);
        assert_eq!(ids("chat:nothere"), Vec::<i64>::new(), "an unknown name matches nothing");
        assert_eq!(kinds("tag:zzz")[0].0, "text");
        assert_eq!(interpret(&c, "videos hiking").unwrap().chips.iter().map(|c| c.kind).collect::<Vec<_>>(), ["kind", "chat"]);
    }
}
