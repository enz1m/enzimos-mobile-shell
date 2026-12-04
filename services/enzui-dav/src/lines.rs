//! The content lines vCard and iCalendar share (RFC 6350 / 5545): folded lines, a name with
//! parameters, a value

#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    /// upper case, without a group ("item1.TEL" → "TEL")
    pub name: String,
    /// (name upper case, value without quotes)
    pub params: Vec<(String, String)>,
    pub value: String,
    /// the line as it came (unfolded), to write back untouched
    pub raw: String,
}

impl Prop {
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// TYPE values (TYPE=WORK,VOICE or TYPE=work;TYPE=cell), lower case
    pub fn types(&self) -> Vec<String> {
        self.params
            .iter()
            .filter(|(n, _)| n == "TYPE")
            .flat_map(|(_, v)| v.split(',').map(|t| t.trim().to_ascii_lowercase()))
            .collect()
    }
}

/// Unfold (a line starting with a space or tab continues the one before)
pub fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(rest) = line.strip_prefix([' ', '\t']) {
            if let Some(last) = out.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        if !line.is_empty() {
            out.push(line.to_owned());
        }
    }
    out
}

pub fn parse(line: &str) -> Option<Prop> {
    // name and parameters up to the first ':' outside quotes
    let mut in_quotes = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = split_unquoted(head, ';').into_iter();
    let name = parts.next()?;
    let name = name.rsplit('.').next().unwrap_or(&name).to_ascii_uppercase();
    let params = parts
        .map(|p| match p.split_once('=') {
            Some((n, v)) => (n.to_ascii_uppercase(), v.trim_matches('"').to_owned()),
            // vCard 2.1's bare types ("TEL;CELL:")
            None => ("TYPE".to_owned(), p),
        })
        .collect();
    Some(Prop { name, params, value: value.to_owned(), raw: line.to_owned() })
}

fn split_unquoted(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut q = false;
    for c in s.chars() {
        if c == '"' {
            q = !q;
        }
        if c == sep && !q {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

/// A text value's escapes undone (\n, \, \; \\)
pub fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn escape(v: &str) -> String {
    v.replace('\\', "\\\\").replace('\n', "\\n").replace(',', "\\,").replace(';', "\\;")
}

/// A structured value's parts (N, ADR: separated by unescaped ';')
pub fn components(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut it = v.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => {
                cur.push('\\');
                if let Some(n) = it.next() {
                    cur.push(n);
                }
            }
            ';' => out.push(unescape(&std::mem::take(&mut cur))),
            _ => cur.push(c),
        }
    }
    out.push(unescape(&cur));
    out
}

/// Fold a line at 75 octets (on a character boundary), with CRLF
pub fn fold(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + 8);
    let mut count = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if count + n > 75 {
            out.push_str("\r\n ");
            count = 1;
        }
        out.push(c);
        count += n;
    }
    out.push_str("\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unfolds_and_parses() {
        let l = unfold("FN:Zed\r\nNOTE:a long\r\n  note\r\nitem1.TEL;TYPE=\"work,voice\":+1\r\n");
        assert_eq!(l, vec!["FN:Zed", "NOTE:a long note", "item1.TEL;TYPE=\"work,voice\":+1"]);
        let p = parse(&l[2]).unwrap();
        assert_eq!(p.name, "TEL");
        assert_eq!(p.types(), vec!["work", "voice"]);
        assert_eq!(p.value, "+1");
    }

    #[test]
    fn structured_and_escapes() {
        assert_eq!(components("Doe;Jane\\;x;;;"), vec!["Doe", "Jane;x", "", "", ""]);
        assert_eq!(unescape(escape("a,b;c\nd\\").as_str()), "a,b;c\nd\\");
        let f = fold(&"x".repeat(160));
        assert!(f.split("\r\n").all(|l| l.len() <= 75));
    }
}
