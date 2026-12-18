//! vCard (3.0 and 4.0 read, 3.0 written) ↔ the phone's contact fields (EnzDav's JSON). Writing
//! starts from the server's own text: what the phone has no field for (groups, custom fields,
//! a full-size photo) is kept as it was.

use base64::Engine;
use serde_json::{Value, json};

use crate::lines::{self, Prop, components, escape, fold, unescape};

/// The properties the phone keeps (the rest stay as the server had them)
const MANAGED: &[&str] = &["FN", "N", "TEL", "EMAIL", "URL", "ADR", "ORG", "TITLE", "NOTE", "BDAY"];

fn props(text: &str) -> Vec<Prop> {
    lines::unfold(text).iter().filter_map(|l| lines::parse(l)).collect()
}

fn phone_type(types: &[String]) -> &'static str {
    let has = |t: &str| types.iter().any(|x| x == t);
    if has("cell") || has("mobile") || has("iphone") {
        "mobile"
    } else if has("fax") {
        "fax"
    } else if has("pager") {
        "pager"
    } else if has("work") {
        "work"
    } else if has("home") {
        "home"
    } else if has("main") {
        "main"
    } else {
        "other"
    }
}

fn place_type(types: &[String]) -> &'static str {
    if types.iter().any(|t| t == "work") {
        "work"
    } else if types.iter().any(|t| t == "home") {
        "home"
    } else {
        "other"
    }
}

/// "19900501", "1990-05-01", "--0501", "--05-01" → "1990-05-01" / "--05-01" (Android's form)
fn birthday(v: &str) -> Option<String> {
    let v = v.split('T').next().unwrap_or(v);
    if let Some(md) = v.strip_prefix("--") {
        let d: String = md.chars().filter(char::is_ascii_digit).collect();
        return (d.len() == 4).then(|| format!("--{}-{}", &d[..2], &d[2..]));
    }
    let d: String = v.chars().filter(char::is_ascii_digit).collect();
    (d.len() == 8).then(|| format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]))
}

/// The contact in a vCard
pub fn parse(text: &str) -> Option<Value> {
    let ps = props(text);
    if !ps.iter().any(|p| p.name == "BEGIN" && p.value.eq_ignore_ascii_case("VCARD")) {
        return None;
    }
    let mut k = json!({ "phones": [], "emails": [], "urls": [], "addresses": [] });
    for p in &ps {
        match p.name.as_str() {
            "FN" => k["display"] = json!(unescape(&p.value)),
            "N" => {
                let c = components(&p.value);
                let at = |i: usize| c.get(i).cloned().unwrap_or_default();
                k["family"] = json!(at(0));
                k["given"] = json!(at(1));
                k["middle"] = json!(at(2));
                k["prefix"] = json!(at(3));
                k["suffix"] = json!(at(4));
            }
            "TEL" => {
                let v = unescape(p.value.trim_start_matches("tel:"));
                if !v.is_empty() {
                    k["phones"].as_array_mut()?.push(json!({ "value": v, "type": phone_type(&p.types()) }));
                }
            }
            "EMAIL" => {
                let v = unescape(p.value.trim_start_matches("mailto:"));
                if !v.is_empty() {
                    k["emails"].as_array_mut()?.push(json!({ "value": v, "type": place_type(&p.types()) }));
                }
            }
            "URL" => k["urls"].as_array_mut()?.push(json!(unescape(&p.value))),
            "ADR" => {
                let c = components(&p.value);
                let at = |i: usize| c.get(i).cloned().unwrap_or_default();
                // (post office box and extended address joined to the street)
                let street = [at(0), at(1), at(2)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
                k["addresses"].as_array_mut()?.push(json!({
                    "street": street, "city": at(3), "region": at(4), "postcode": at(5), "country": at(6),
                    "type": place_type(&p.types()),
                }));
            }
            "ORG" => k["company"] = json!(components(&p.value).into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")),
            "TITLE" => k["title"] = json!(unescape(&p.value)),
            "NOTE" => k["note"] = json!(unescape(&p.value)),
            "BDAY" => {
                if let Some(b) = birthday(&p.value) {
                    k["birthday"] = json!(b);
                }
            }
            "PHOTO" => {
                let enc = p.param("ENCODING").map(str::to_ascii_lowercase);
                let data = if let Some(rest) = p.value.strip_prefix("data:") {
                    rest.split_once(";base64,").map(|(_, d)| d.to_owned())
                } else if matches!(enc.as_deref(), Some("b" | "base64")) {
                    Some(p.value.clone())
                } else {
                    None
                };
                if let Some(d) = data.filter(|d| base64::engine::general_purpose::STANDARD.decode(d.as_bytes()).is_ok()) {
                    k["photo"] = json!(d);
                }
            }
            _ => {}
        }
    }
    // a name to show
    if k["display"].as_str().unwrap_or("").is_empty() {
        let parts: Vec<&str> = ["given", "middle", "family"].iter().filter_map(|f| k[*f].as_str()).filter(|s| !s.is_empty()).collect();
        let name = if parts.is_empty() {
            k["company"].as_str().or_else(|| k["emails"][0]["value"].as_str()).or_else(|| k["phones"][0]["value"].as_str()).unwrap_or("").to_owned()
        } else {
            parts.join(" ")
        };
        k["display"] = json!(name);
    }
    Some(k)
}

/// The vCard for a contact: the server's text (if any) with the phone's fields in place of its own
pub fn write(k: &Value, orig: &str, uid: &str) -> String {
    let s = |f: &str| k[f].as_str().unwrap_or("").to_owned();
    let mut out = String::new();
    out.push_str("BEGIN:VCARD\r\nVERSION:3.0\r\n");
    let old = props(orig);
    let mut had_uid = false;
    let mut had_photo = false;
    for p in &old {
        if matches!(p.name.as_str(), "BEGIN" | "END" | "VERSION" | "PRODID") || MANAGED.contains(&p.name.as_str()) {
            continue;
        }
        // (vCard 4's PHOTO form isn't 3.0: the phone's photo goes instead)
        if p.name == "PHOTO" {
            if p.value.starts_with("data:") {
                continue;
            }
            had_photo = true;
        }
        had_uid |= p.name == "UID";
        out.push_str(&fold(&p.raw));
    }
    out.push_str("PRODID:-//enzimOS//enzimos-dav//EN\r\n");
    if !had_uid {
        out.push_str(&fold(&format!("UID:{}", escape(uid))));
    }
    let display = s("display");
    out.push_str(&fold(&format!("FN:{}", escape(&display))));
    out.push_str(&fold(&format!(
        "N:{};{};{};{};{}",
        escape(&s("family")),
        escape(&s("given")),
        escape(&s("middle")),
        escape(&s("prefix")),
        escape(&s("suffix"))
    )));
    for p in k["phones"].as_array().into_iter().flatten() {
        let t = match p["type"].as_str().unwrap_or("") {
            "mobile" => ";TYPE=CELL",
            "home" => ";TYPE=HOME",
            "work" => ";TYPE=WORK",
            "main" => ";TYPE=MAIN",
            "fax" => ";TYPE=FAX",
            "pager" => ";TYPE=PAGER",
            _ => "",
        };
        out.push_str(&fold(&format!("TEL{t}:{}", escape(p["value"].as_str().unwrap_or("")))));
    }
    for e in k["emails"].as_array().into_iter().flatten() {
        let t = match e["type"].as_str().unwrap_or("") {
            "home" => ";TYPE=HOME",
            "work" => ";TYPE=WORK",
            _ => "",
        };
        out.push_str(&fold(&format!("EMAIL;TYPE=INTERNET{t}:{}", escape(e["value"].as_str().unwrap_or("")))));
    }
    for u in k["urls"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        out.push_str(&fold(&format!("URL:{}", escape(u))));
    }
    for a in k["addresses"].as_array().into_iter().flatten() {
        let g = |f: &str| escape(a[f].as_str().unwrap_or(""));
        let t = match a["type"].as_str().unwrap_or("") {
            "home" => ";TYPE=HOME",
            "work" => ";TYPE=WORK",
            _ => "",
        };
        out.push_str(&fold(&format!("ADR{t}:;;{};{};{};{};{}", g("street"), g("city"), g("region"), g("postcode"), g("country"))));
    }
    if !s("company").is_empty() {
        out.push_str(&fold(&format!("ORG:{}", escape(&s("company")))));
    }
    if !s("title").is_empty() {
        out.push_str(&fold(&format!("TITLE:{}", escape(&s("title")))));
    }
    if !s("note").is_empty() {
        out.push_str(&fold(&format!("NOTE:{}", escape(&s("note")))));
    }
    if !s("birthday").is_empty() {
        out.push_str(&fold(&format!("BDAY:{}", s("birthday"))));
    }
    // the server's photo stays (the phone keeps a smaller copy); one set on the phone goes up
    if !had_photo && !s("photo").is_empty() {
        out.push_str(&fold(&format!("PHOTO;ENCODING=b;TYPE=JPEG:{}", s("photo"))));
    }
    out.push_str("END:VCARD\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:u-1\r\nFN:Zed Testperson\r\nN:Testperson;Zed;;;\r\n\
TEL;TYPE=CELL:+353 1 555 0101\r\nitem1.EMAIL;TYPE=INTERNET,WORK:zed@example.com\r\nORG:Example Ltd;Sales\r\n\
CATEGORIES:friends\r\nBDAY:--0501\r\nNOTE:line one\\nline two\r\nEND:VCARD\r\n";

    #[test]
    fn reads_a_card() {
        let k = parse(CARD).unwrap();
        assert_eq!(k["display"], "Zed Testperson");
        assert_eq!(k["given"], "Zed");
        assert_eq!(k["phones"][0], json!({"value": "+353 1 555 0101", "type": "mobile"}));
        assert_eq!(k["emails"][0]["type"], "work");
        assert_eq!(k["company"], "Example Ltd, Sales");
        assert_eq!(k["birthday"], "--05-01");
        assert_eq!(k["note"], "line one\nline two");
    }

    #[test]
    fn writes_back_keeping_the_rest() {
        let mut k = parse(CARD).unwrap();
        k["phones"].as_array_mut().unwrap().push(json!({"value": "+1 555", "type": "home"}));
        let out = write(&k, CARD, "ignored");
        assert!(out.contains("CATEGORIES:friends"));
        assert!(out.contains("UID:u-1") && !out.contains("ignored"));
        assert!(out.contains("TEL;TYPE=HOME:+1 555"));
        let again = parse(&out).unwrap();
        assert_eq!(again["phones"].as_array().unwrap().len(), 2);
        assert_eq!(again["note"], "line one\nline two");
    }

    #[test]
    fn vcard4_photo_and_names() {
        let k = parse("BEGIN:VCARD\nVERSION:4.0\nN:;;;;\nEMAIL:a@b.c\nPHOTO:data:image/jpeg;base64,AAAA\nEND:VCARD\n").unwrap();
        assert_eq!(k["display"], "a@b.c");
        assert_eq!(k["photo"], "AAAA");
    }
}
