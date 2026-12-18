//! One account's sync, both ways. The phone's changes go up first (a change made on both sides
//! meanwhile: the server's copy wins), then the server's changes come down. Each address book
//! and calendar is synced on its own: a failure in one leaves the others alone.

use std::collections::HashMap;

use serde_json::json;
use url::Url;

use crate::android::{items, op};
use crate::dav::{Client, Collection};
use crate::{ical, vcard};

#[derive(Default, Debug, Clone, serde::Serialize)]
pub struct Counts {
    pub contacts: usize,
    pub events: usize,
    /// changes sent to the server / taken from it
    pub up: usize,
    pub down: usize,
    /// collections that didn't sync, with why
    pub problems: Vec<String>,
}

pub fn new_uid() -> String {
    let mut b = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = std::io::Read::read_exact(&mut f, &mut b);
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// The address books, merged into the account's contacts (new contacts made on the phone go to
/// the first one)
pub fn contacts(c: &Client, account: &str, books: &[Collection], n: &mut Counts) -> Result<(), String> {
    let writable: Vec<&Collection> = books.iter().filter(|b| !b.readonly).collect();
    let mut local = items("contacts", json!({ "account": account }))?;
    // the server's items: url → (etag, book)
    let mut remote: HashMap<String, (String, usize)> = HashMap::new();
    let mut listed = vec![false; books.len()];
    for (i, b) in books.iter().enumerate() {
        let Ok(u) = Url::parse(&b.url) else { continue };
        match c.list(&u) {
            Ok(list) => {
                listed[i] = true;
                for (href, etag) in list {
                    remote.insert(href.to_string(), (etag, i));
                }
            }
            Err(e) => n.problems.push(format!("{}: {e}", b.name)),
        }
    }
    let book_listed = |href: &str| books.iter().enumerate().any(|(i, b)| listed[i] && href.starts_with(&b.url));
    // the phone's changes up
    for it in local.iter_mut() {
        let id = it["id"].as_i64().unwrap_or(-1);
        let href = it["href"].as_str().unwrap_or("").to_owned();
        let etag = it["etag"].as_str().unwrap_or("").to_owned();
        if it["deleted"] == true {
            // (already gone or changed there: removed here all the same)
            if !href.is_empty()
                && let Ok(u) = Url::parse(&href)
            {
                let _ = c.delete(&u, &etag);
            }
            op("contact_delete", json!({ "account": account, "id": id }))?;
            remote.remove(&href);
            it["gone"] = json!(true);
            n.up += 1;
            continue;
        }
        if it["dirty"] != true {
            continue;
        }
        let Some(k) = it.get("contact").cloned() else { continue };
        let orig = it["orig"].as_str().unwrap_or("").to_owned();
        let (url, is_new) = if href.is_empty() {
            let Some(b) = writable.first() else { continue };
            let uid = new_uid();
            (Url::parse(&b.url).ok().and_then(|u| u.join(&format!("{uid}.vcf")).ok()), true)
        } else {
            // (read-only address book: the server's copy comes back)
            if !books.iter().any(|b| !b.readonly && href.starts_with(&b.url)) {
                it["etag"] = json!("");
                continue;
            }
            (Url::parse(&href).ok(), false)
        };
        let Some(url) = url else { continue };
        let uid = url.path_segments().and_then(|mut s| s.next_back().map(|f| f.trim_end_matches(".vcf").to_owned())).unwrap_or_else(new_uid);
        let text = vcard::write(&k, &orig, &uid);
        match c.put(&url, &text, if is_new { None } else { Some(&etag) }, false) {
            Ok(new_etag) => {
                let e = new_etag.unwrap_or_default();
                op("contact_clean", json!({ "account": account, "id": id, "href": url.to_string(), "etag": e, "orig": text }))?;
                it["href"] = json!(url.to_string());
                it["etag"] = json!(e);
                // (no ETag given: fetched again below, as the server keeps it)
                let book = remote.get(url.as_str()).map(|r| r.1).or_else(|| books.iter().position(|b| url.as_str().starts_with(&b.url))).unwrap_or(0);
                remote.insert(url.to_string(), (e, book));
                n.up += 1;
            }
            Err(e) if e == "conflict" => {}
            Err(e) => n.problems.push(e),
        }
    }
    // the server's changes down
    let known: HashMap<String, (i64, String)> = local
        .iter()
        .filter(|it| it["gone"] != true)
        .filter_map(|it| Some((it["href"].as_str().filter(|h| !h.is_empty())?.to_owned(), (it["id"].as_i64()?, it["etag"].as_str().unwrap_or("").to_owned()))))
        .collect();
    let mut wanted: Vec<Vec<Url>> = vec![Vec::new(); books.len()];
    for (href, (etag, b)) in &remote {
        let same = known.get(href).is_some_and(|(_, e)| !e.is_empty() && e == etag);
        if !same && let Ok(u) = Url::parse(href) {
            wanted[*b].push(u);
        }
    }
    for (i, b) in books.iter().enumerate() {
        if wanted[i].is_empty() {
            continue;
        }
        let Ok(u) = Url::parse(&b.url) else { continue };
        match c.multiget(&u, &wanted[i], false) {
            Ok(got) => {
                for (href, etag, text) in got {
                    let Some(k) = vcard::parse(&text) else { continue };
                    let mut req = json!({ "account": account, "href": href.to_string(), "etag": etag, "orig": text, "contact": k });
                    if let Some((id, _)) = known.get(href.as_str()) {
                        req["id"] = json!(id);
                    }
                    op("contact_put", req)?;
                    n.down += 1;
                }
            }
            Err(e) => n.problems.push(format!("{}: {e}", b.name)),
        }
    }
    // gone from the server (only from address books listed just now)
    for it in &local {
        let href = it["href"].as_str().unwrap_or("");
        if it["gone"] == true || href.is_empty() || it["dirty"] == true || !book_listed(href) || remote.contains_key(href) {
            continue;
        }
        op("contact_delete", json!({ "account": account, "id": it["id"] }))?;
        n.down += 1;
    }
    n.contacts = remote.len();
    Ok(())
}

/// The calendars: one Android calendar per server calendar
pub fn calendars(c: &Client, account: &str, cals: &[Collection], tz: &str, n: &mut Counts) -> Result<(), String> {
    let existing = items("calendars", json!({ "account": account }))?;
    // calendars gone from the server
    for e in &existing {
        let url = e["url"].as_str().unwrap_or("");
        if !cals.iter().any(|c| c.url == url) {
            op("calendar_delete", json!({ "account": account, "id": e["id"] }))?;
        }
    }
    for cal in cals {
        let have = existing.iter().find(|e| e["url"].as_str() == Some(cal.url.as_str()));
        let mut req = json!({
            "account": account, "url": cal.url, "name": cal.name, "readonly": cal.readonly,
            "color": cal.color.map(|c| c as i32).unwrap_or(0xff3a_7bd5_u32 as i32),
            "token": "",
        });
        if let Some(h) = have {
            req["id"] = h["id"].clone();
        }
        let id = op("calendar_put", req)?["id"].as_i64().unwrap_or(-1);
        if let Err(e) = calendar(c, account, cal, id, tz, n) {
            n.problems.push(format!("{}: {e}", cal.name));
        }
    }
    Ok(())
}

fn calendar(c: &Client, account: &str, cal: &Collection, id: i64, tz: &str, n: &mut Counts) -> Result<(), String> {
    let base = Url::parse(&cal.url).map_err(|e| e.to_string())?;
    let mut remote: HashMap<String, String> = c.list(&base)?.into_iter().map(|(u, e)| (u.to_string(), e)).collect();
    let mut local = items("events", json!({ "calendar": id }))?;
    // the phone's changes up
    for it in local.iter_mut() {
        let eid = it["id"].as_i64().unwrap_or(-1);
        let href = it["href"].as_str().unwrap_or("").to_owned();
        let etag = it["etag"].as_str().unwrap_or("").to_owned();
        if cal.readonly && (it["deleted"] == true || it["dirty"] == true) {
            // (a read-only calendar: the server's copy comes back)
            if it["deleted"] == true {
                op("event_delete", json!({ "account": account, "id": eid }))?;
            }
            it["etag"] = json!("");
            continue;
        }
        if it["deleted"] == true {
            if !href.is_empty()
                && let Ok(u) = Url::parse(&href)
            {
                let _ = c.delete(&u, &etag);
            }
            op("event_delete", json!({ "account": account, "id": eid }))?;
            remote.remove(&href);
            it["gone"] = json!(true);
            n.up += 1;
            continue;
        }
        if it["dirty"] != true {
            continue;
        }
        let Some(ev) = it.get("event").cloned() else { continue };
        let orig = it["orig"].as_str().unwrap_or("").to_owned();
        let uid = ev["uid"].as_str().filter(|u| !u.is_empty()).map(str::to_owned).unwrap_or_else(new_uid);
        let is_new = href.is_empty();
        let url = if is_new { base.join(&format!("{uid}.ics")).ok() } else { Url::parse(&href).ok() };
        let Some(url) = url else { continue };
        let text = ical::write(&ev, &orig, &uid);
        match c.put(&url, &text, if is_new { None } else { Some(&etag) }, true) {
            Ok(new_etag) => {
                let e = new_etag.unwrap_or_default();
                op("event_clean", json!({ "account": account, "id": eid, "href": url.to_string(), "etag": e, "orig": text }))?;
                it["href"] = json!(url.to_string());
                it["etag"] = json!(e.clone());
                remote.insert(url.to_string(), e);
                n.up += 1;
            }
            Err(e) if e == "conflict" => {}
            Err(e) => n.problems.push(e),
        }
    }
    // the server's changes down
    let known: HashMap<String, (i64, String)> = local
        .iter()
        .filter(|it| it["gone"] != true)
        .filter_map(|it| Some((it["href"].as_str().filter(|h| !h.is_empty())?.to_owned(), (it["id"].as_i64()?, it["etag"].as_str().unwrap_or("").to_owned()))))
        .collect();
    let wanted: Vec<Url> = remote
        .iter()
        .filter(|(h, e)| !known.get(*h).is_some_and(|(_, le)| !le.is_empty() && le == *e))
        .filter_map(|(h, _)| Url::parse(h).ok())
        .collect();
    if !wanted.is_empty() {
        for (href, etag, text) in c.multiget(&base, &wanted, true)? {
            let Some(ev) = ical::parse(&text, tz) else { continue };
            let mut req = json!({ "account": account, "calendar": id, "href": href.to_string(), "etag": etag, "orig": text, "event": ev });
            if let Some((eid, _)) = known.get(href.as_str()) {
                req["id"] = json!(eid);
            }
            op("event_put", req)?;
            n.down += 1;
        }
    }
    for it in &local {
        let href = it["href"].as_str().unwrap_or("");
        if it["gone"] == true || href.is_empty() || it["dirty"] == true || remote.contains_key(href) {
            continue;
        }
        op("event_delete", json!({ "account": account, "id": it["id"] }))?;
        n.down += 1;
    }
    n.events += remote.len();
    Ok(())
}
