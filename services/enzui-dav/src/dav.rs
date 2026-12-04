//! WebDAV for CalDAV and CardDAV (RFC 4918, 4791, 6352, 6764): finding the user's calendars and
//! address books from a server address, listing a collection's items with their ETags, fetching
//! items, writing and deleting them.

use std::io::Read;
use std::time::Duration;

use url::Url;

const DAV: &str = "DAV:";
const CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
const CARDDAV: &str = "urn:ietf:params:xml:ns:carddav";
const CS: &str = "http://calendarserver.org/ns/";
const APPLE: &str = "http://apple.com/ns/ical/";
/// (a server's answer larger than this is refused)
const MAX_BODY: u64 = 64 * 1024 * 1024;

pub struct Client {
    agent: ureq::Agent,
    auth: String,
}

pub struct Resp {
    pub status: u16,
    pub etag: Option<String>,
    pub body: String,
    pub url: Url,
}

/// One property of a PROPFIND / REPORT answer
#[derive(Debug, Default, Clone)]
pub struct PropVal {
    pub text: String,
    /// its child elements' names ("{ns}name"), e.g. resourcetype's
    pub children: Vec<String>,
    /// the hrefs inside it (current-user-principal, *-home-set)
    pub hrefs: Vec<String>,
    /// comp name attributes (supported-calendar-component-set)
    pub comps: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Response {
    pub href: Url,
    pub props: Vec<(String, PropVal)>,
    pub status_ok: bool,
}

impl Response {
    pub fn prop(&self, ns: &str, name: &str) -> Option<&PropVal> {
        let key = format!("{{{ns}}}{name}");
        self.props.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    fn is(&self, ns: &str, name: &str) -> bool {
        let key = format!("{{{ns}}}{name}");
        self.prop(DAV, "resourcetype").is_some_and(|r| r.children.contains(&key))
    }
}

/// A calendar or address book on the server
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Collection {
    pub url: String,
    pub name: String,
    /// ARGB (calendars)
    pub color: Option<u32>,
    pub readonly: bool,
}

pub struct Found {
    pub calendars: Vec<Collection>,
    pub books: Vec<Collection>,
}

// (ring: it cross-builds for the phone; its provider lacks the post-quantum key exchange)
#[allow(deprecated)]
fn tls() -> std::sync::Arc<rustls::ClientConfig> {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    std::sync::Arc::new(
        rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

impl Client {
    pub fn new(user: &str, password: &str) -> Client {
        use base64::Engine;
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .redirects(0)
            .tls_config(tls())
            .user_agent("enzimOS-dav/0.1")
            .build();
        let auth = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}")));
        Client { agent, auth }
    }

    /// A request (redirects followed, up to five); any HTTP status comes back as a Resp
    pub fn send(&self, method: &str, url: &Url, headers: &[(&str, &str)], body: Option<&str>) -> Result<Resp, String> {
        let mut url = url.clone();
        for _ in 0..6 {
            let mut req = self.agent.request_url(method, &url).set("Authorization", &self.auth);
            for (k, v) in headers {
                req = req.set(k, v);
            }
            let res = match body {
                Some(b) => req.send_string(b),
                None => req.call(),
            };
            let r = match res {
                Ok(r) => r,
                Err(ureq::Error::Status(_, r)) => r,
                Err(ureq::Error::Transport(t)) => return Err(transport(&t)),
            };
            let status = r.status();
            let location = r.header("Location").map(str::to_owned);
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                if let Some(next) = location.as_deref().and_then(|l| url.join(l).ok()) {
                    // (a redirect to plain HTTP isn't followed: the password would go in the clear)
                    if url.scheme() == "https" && next.scheme() != "https" {
                        return Err("The server redirected to an unencrypted address".into());
                    }
                    url = next;
                    continue;
                }
            }
            let etag = r.header("ETag").map(str::to_owned);
            let mut body = String::new();
            r.into_reader().take(MAX_BODY).read_to_string(&mut body).map_err(|e| e.to_string())?;
            return Ok(Resp { status, etag, body, url });
        }
        Err("Too many redirects".into())
    }

    fn multistatus(&self, method: &str, url: &Url, depth: &str, body: &str) -> Result<(Url, Vec<Response>), String> {
        let r = self.send(method, url, &[("Depth", depth), ("Content-Type", "application/xml; charset=utf-8")], Some(body))?;
        match r.status {
            207 => Ok((r.url.clone(), parse_multistatus(&r.url, &r.body)?)),
            401 => Err("The server didn't accept the user name or password".into()),
            403 => Err("The server refused access".into()),
            404 => Err("Not found on the server".into()),
            s => Err(format!("The server answered {s}")),
        }
    }

    pub fn propfind(&self, url: &Url, depth: &str, props: &str) -> Result<(Url, Vec<Response>), String> {
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:" xmlns:c="{CALDAV}" xmlns:r="{CARDDAV}" xmlns:cs="{CS}" xmlns:a="{APPLE}"><d:prop>{props}</d:prop></d:propfind>"#
        );
        self.multistatus("PROPFIND", url, depth, &body)
    }

    /// Find the user's calendars and address books from a server address
    pub fn discover(&self, base: &Url) -> Result<Found, String> {
        let mut candidates = vec![base.clone()];
        for w in ["/.well-known/caldav", "/.well-known/carddav"] {
            if let Ok(u) = base.join(w) {
                candidates.push(u);
            }
        }
        let mut principal: Option<Url> = None;
        let mut last_err = String::from("No CalDAV or CardDAV service at that address");
        for c in &candidates {
            match self.propfind(c, "0", "<d:current-user-principal/>") {
                Ok((at, rs)) => {
                    if let Some(h) = rs.iter().find_map(|r| r.prop(DAV, "current-user-principal").and_then(|p| p.hrefs.first().cloned())) {
                        principal = at.join(&h).ok();
                        break;
                    }
                }
                Err(e) => {
                    if e.contains("password") {
                        return Err(e);
                    }
                    last_err = e;
                }
            }
        }
        let principal = principal.ok_or(last_err)?;
        let (at, rs) = self.propfind(&principal, "0", "<c:calendar-home-set/><r:addressbook-home-set/>")?;
        let home = |ns: &str, name: &str| -> Vec<Url> {
            rs.iter().filter_map(|r| r.prop(ns, name)).flat_map(|p| p.hrefs.iter().filter_map(|h| at.join(h).ok())).collect()
        };
        let mut found = Found { calendars: Vec::new(), books: Vec::new() };
        let props = "<d:resourcetype/><d:displayname/><a:calendar-color/><c:supported-calendar-component-set/><d:current-user-privilege-set/>";
        for h in home(CALDAV, "calendar-home-set") {
            let (_, list) = self.propfind(&h, "1", props)?;
            for r in list.iter().filter(|r| r.status_ok && r.is(CALDAV, "calendar")) {
                // events only (task lists are left out)
                let comps = r.prop(CALDAV, "supported-calendar-component-set").map(|p| p.comps.clone()).unwrap_or_default();
                if !comps.is_empty() && !comps.iter().any(|c| c.eq_ignore_ascii_case("VEVENT")) {
                    continue;
                }
                found.calendars.push(collection(r));
            }
        }
        for h in home(CARDDAV, "addressbook-home-set") {
            let (_, list) = self.propfind(&h, "1", props)?;
            for r in list.iter().filter(|r| r.status_ok && r.is(CARDDAV, "addressbook")) {
                found.books.push(collection(r));
            }
        }
        if found.calendars.is_empty() && found.books.is_empty() {
            return Err("The server has no calendars or address books for this user".into());
        }
        Ok(found)
    }

    /// A collection's items: (url, etag)
    pub fn list(&self, collection: &Url) -> Result<Vec<(Url, String)>, String> {
        let (_, rs) = self.propfind(collection, "1", "<d:resourcetype/><d:getetag/>")?;
        Ok(rs
            .into_iter()
            .filter(|r| r.status_ok && r.href.path() != collection.path() && r.prop(DAV, "resourcetype").is_none_or(|t| t.children.is_empty()))
            .filter_map(|r| {
                let etag = r.prop(DAV, "getetag")?.text.clone();
                Some((r.href, etag))
            })
            .collect())
    }

    /// Items' text with their ETags (calendar- or addressbook-multiget)
    pub fn multiget(&self, collection: &Url, items: &[Url], calendar: bool) -> Result<Vec<(Url, String, String)>, String> {
        let mut out = Vec::new();
        for chunk in items.chunks(50) {
            let hrefs: String = chunk.iter().map(|u| format!("<d:href>{}</d:href>", xml_escape(u.path()))).collect();
            let (report, data) = if calendar { ("c:calendar-multiget", "c:calendar-data") } else { ("r:addressbook-multiget", "r:address-data") };
            let body = format!(
                r#"<?xml version="1.0" encoding="utf-8"?><{report} xmlns:d="DAV:" xmlns:c="{CALDAV}" xmlns:r="{CARDDAV}"><d:prop><d:getetag/><{data}/></d:prop>{hrefs}</{report}>"#
            );
            let (_, rs) = self.multistatus("REPORT", collection, "1", &body)?;
            for r in rs.into_iter().filter(|r| r.status_ok) {
                let ns = if calendar { CALDAV } else { CARDDAV };
                let text = r.prop(ns, if calendar { "calendar-data" } else { "address-data" }).map(|p| p.text.clone()).unwrap_or_default();
                let etag = r.prop(DAV, "getetag").map(|p| p.text.clone()).unwrap_or_default();
                if !text.is_empty() {
                    out.push((r.href, etag, text));
                }
            }
        }
        Ok(out)
    }

    /// Write an item: a new one only if nothing is there, a changed one only if unchanged on the
    /// server since (its ETag). Ok(Some(etag)) / Ok(None): written, the server gave no ETag;
    /// Err("conflict"): the server's copy changed meanwhile
    pub fn put(&self, url: &Url, text: &str, etag: Option<&str>, calendar: bool) -> Result<Option<String>, String> {
        let ct = if calendar { "text/calendar; charset=utf-8" } else { "text/vcard; charset=utf-8" };
        let mut headers = vec![("Content-Type", ct)];
        match etag {
            Some(e) if !e.is_empty() => headers.push(("If-Match", e)),
            Some(_) => {}
            None => headers.push(("If-None-Match", "*")),
        }
        let r = self.send("PUT", url, &headers, Some(text))?;
        match r.status {
            200..=299 => Ok(r.etag.filter(|e| !e.starts_with("W/"))),
            412 => Err("conflict".into()),
            s => Err(format!("The server didn't take a change ({s})")),
        }
    }

    pub fn delete(&self, url: &Url, etag: &str) -> Result<(), String> {
        let headers: Vec<(&str, &str)> = if etag.is_empty() { vec![] } else { vec![("If-Match", etag)] };
        let r = self.send("DELETE", url, &headers, None)?;
        match r.status {
            200..=299 | 404 | 410 => Ok(()),
            412 => Err("conflict".into()),
            s => Err(format!("The server didn't delete an item ({s})")),
        }
    }
}

fn transport(t: &ureq::Transport) -> String {
    let m = t.to_string();
    if m.contains("certificate") || m.contains("Certificate") {
        "The server's certificate isn't trusted".into()
    } else if m.contains("resolve") || m.contains("Dns") || m.contains("dns") {
        "The server's name wasn't found".into()
    } else if m.contains("refused") || m.contains("timed out") || m.contains("Connection") {
        "The server can't be reached".into()
    } else {
        m
    }
}

fn collection(r: &Response) -> Collection {
    let name = r.prop(DAV, "displayname").map(|p| p.text.trim().to_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| {
        r.href.path_segments().and_then(|s| s.filter(|x| !x.is_empty()).last().map(str::to_owned)).unwrap_or_else(|| "Calendar".into())
    });
    let color = r.prop(APPLE, "calendar-color").and_then(|p| parse_color(&p.text));
    // read only when the server lists the user's rights and writing isn't one of them
    let readonly = r.prop(DAV, "current-user-privilege-set").is_some_and(|p| {
        !p.children.is_empty() && !p.children.iter().any(|c| c.ends_with("}write") || c.ends_with("}write-content") || c.ends_with("}all"))
    });
    Collection { url: r.href.to_string(), name, color, readonly }
}

/// "#RRGGBB" or "#RRGGBBAA" → ARGB
fn parse_color(s: &str) -> Option<u32> {
    let h = s.trim().trim_start_matches('#');
    let rgb = u32::from_str_radix(h.get(..6)?, 16).ok()?;
    Some(0xff00_0000 | rgb)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn parse_multistatus(base: &Url, body: &str) -> Result<Vec<Response>, String> {
    let doc = roxmltree::Document::parse_with_options(body, roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() })
        .map_err(|e| format!("The server's answer isn't readable ({e})"))?;
    let key = |n: &roxmltree::Node| format!("{{{}}}{}", n.tag_name().namespace().unwrap_or(""), n.tag_name().name());
    let is = |n: &roxmltree::Node, name: &str| n.is_element() && n.tag_name().namespace() == Some(DAV) && n.tag_name().name() == name;
    let mut out = Vec::new();
    for resp in doc.descendants().filter(|n| is(n, "response")) {
        let Some(href) = resp.children().find(|n| is(n, "href")).and_then(|n| n.text()) else { continue };
        let Ok(href) = base.join(href.trim()) else { continue };
        let mut r = Response { href, props: Vec::new(), status_ok: false };
        // (a response without propstat: its own status)
        let own_ok = resp.children().find(|n| is(n, "status")).and_then(|n| n.text()).is_none_or(|s| s.contains(" 200"));
        for ps in resp.children().filter(|n| is(n, "propstat")) {
            let ok = ps.children().find(|n| is(n, "status")).and_then(|n| n.text()).is_some_and(|s| s.contains(" 200"));
            if !ok {
                continue;
            }
            r.status_ok = true;
            for prop in ps.children().filter(|n| is(n, "prop")) {
                for p in prop.children().filter(|n| n.is_element()) {
                    let mut v = PropVal { text: p.descendants().filter_map(|d| d.is_text().then(|| d.text().unwrap_or(""))).collect(), ..Default::default() };
                    // (a privilege set: the privileges' names)
                    for c in p.descendants().filter(|n| n.is_element() && *n != p) {
                        if is(&c, "href") {
                            v.hrefs.push(c.text().unwrap_or("").trim().to_owned());
                        } else if c.tag_name().name() == "comp" {
                            v.comps.push(c.attribute("name").unwrap_or("").to_owned());
                        } else if !is(&c, "privilege") {
                            v.children.push(key(&c));
                        }
                    }
                    if p.tag_name().name() != "calendar-data" && p.tag_name().name() != "address-data" {
                        v.text = v.text.trim().to_owned();
                    }
                    r.props.push((key(&p), v));
                }
            }
        }
        if !r.status_ok && own_ok && resp.children().any(|n| is(&n, "status")) {
            r.status_ok = true;
        }
        out.push(r);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_multistatus() {
        let base = Url::parse("https://dav.example.com/user/").unwrap();
        let xml = r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/">
<d:response><d:href>/user/work/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
<d:displayname>Work</d:displayname><a:calendar-color>#3A7BD5FF</a:calendar-color>
<c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set>
<d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set></d:prop>
<d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        let rs = parse_multistatus(&base, xml).unwrap();
        assert_eq!(rs[0].href.as_str(), "https://dav.example.com/user/work/");
        assert!(rs[0].is(CALDAV, "calendar"));
        let c = collection(&rs[0]);
        assert_eq!(c.name, "Work");
        assert_eq!(c.color, Some(0xff3a7bd5));
        assert!(c.readonly);
    }
}
