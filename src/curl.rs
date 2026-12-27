//! `curl …` command lines: read one into a request, and write one from a request.

use crate::http::Prepared;
use crate::model::{Auth, Body, BodyKind, Kv, Request, url_decode, url_encode};

/// Split a shell command line into words (POSIX quoting, `$'…'`, `\`-newline).
pub fn split_words(s: &str) -> Result<Vec<String>, String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut have = false;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('\n') => {}
                Some('\r') => {
                    if it.peek() == Some(&'\n') {
                        it.next();
                    }
                }
                Some(n) => {
                    cur.push(n);
                    have = true;
                }
                None => {}
            },
            '\'' => {
                have = true;
                loop {
                    match it.next() {
                        Some('\'') => break,
                        Some(x) => cur.push(x),
                        None => return Err("'".into()),
                    }
                }
            }
            '"' => {
                have = true;
                loop {
                    match it.next() {
                        Some('"') => break,
                        Some('\\') => match it.next() {
                            Some(x @ ('"' | '\\' | '$' | '`')) => cur.push(x),
                            Some('\n') => {}
                            Some(x) => {
                                cur.push('\\');
                                cur.push(x);
                            }
                            None => return Err("\"".into()),
                        },
                        Some(x) => cur.push(x),
                        None => return Err("\"".into()),
                    }
                }
            }
            '$' if it.peek() == Some(&'\'') => {
                it.next();
                have = true;
                loop {
                    match it.next() {
                        Some('\'') => break,
                        Some('\\') => match it.next() {
                            Some('n') => cur.push('\n'),
                            Some('t') => cur.push('\t'),
                            Some('r') => cur.push('\r'),
                            Some('0') => cur.push('\0'),
                            Some('x') => {
                                let h: String = [it.next(), it.next()].iter().flatten().collect();
                                if let Ok(v) = u8::from_str_radix(&h, 16) {
                                    cur.push(v as char);
                                }
                            }
                            Some('u') => {
                                let h: String = (0..4).filter_map(|_| it.next()).collect();
                                if let Some(ch) = u32::from_str_radix(&h, 16).ok().and_then(char::from_u32) {
                                    cur.push(ch);
                                }
                            }
                            Some(x) => cur.push(x),
                            None => return Err("$'".into()),
                        },
                        Some(x) => cur.push(x),
                        None => return Err("$'".into()),
                    }
                }
            }
            c if c.is_whitespace() => {
                if have {
                    out.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            c => {
                cur.push(c);
                have = true;
            }
        }
    }
    if have {
        out.push(cur);
    }
    Ok(out)
}

/// Does this text look like a curl command?
pub fn looks_like_curl(s: &str) -> bool {
    let t = s.trim_start();
    t.starts_with("curl ") || t.starts_with("curl\t") || t.starts_with("curl\\\n")
}

const NO_VALUE: &[&str] = &[
    "-k", "--insecure", "-L", "--location", "-s", "--silent", "-S", "--show-error", "-i",
    "--include", "-v", "--verbose", "--compressed", "-f", "--fail", "-g", "--globoff", "-N",
    "--no-buffer", "--http1.1", "--http2", "-#", "--progress-bar", "--fail-with-body",
];
const IGNORED_VALUE: &[&str] = &[
    "-o", "--output", "-m", "--max-time", "--connect-timeout", "--retry", "-w", "--write-out",
    "-x", "--proxy", "--cacert", "--cert", "--key", "-c", "--cookie-jar", "--resolve",
];

/// Read a curl command into a request. Unsupported options are skipped and listed in the
/// second value.
pub fn parse(cmd: &str) -> Result<(Request, Vec<String>), String> {
    let words = split_words(cmd).map_err(|q| format!("unclosed quote {q}"))?;
    let mut it = words.into_iter().peekable();
    match it.next() {
        Some(w) if w == "curl" || w.ends_with("/curl") => {}
        _ => return Err("not a curl command".into()),
    }
    let mut method: Option<String> = None;
    let mut url: Option<String> = None;
    let mut headers: Vec<Kv> = vec![];
    let mut data: Vec<String> = vec![];
    let mut json_flag = false;
    let mut get = false;
    let mut head = false;
    let mut user: Option<String> = None;
    let mut skipped = vec![];
    let mut form = vec![];
    while let Some(w) = it.next() {
        let (flag, attached) = if let Some(rest) = w.strip_prefix("--") {
            match rest.split_once('=') {
                Some((f, v)) if !f.is_empty() => (format!("--{f}"), Some(v.to_string())),
                _ => (w.clone(), None),
            }
        } else if w.starts_with('-') && w.len() > 2 && !NO_VALUE.contains(&w.as_str()) {
            let f: String = w.chars().take(2).collect();
            if ["-X", "-H", "-d", "-u", "-A", "-b", "-e", "-F"].contains(&f.as_str()) {
                (f, Some(w.chars().skip(2).collect()))
            } else if w[1..].chars().all(|c| "kLsSivfgNG#I".contains(c)) {
                // -sSL: several flags without values
                for c in w[1..].chars() {
                    match c {
                        'G' => get = true,
                        'I' => head = true,
                        _ => {}
                    }
                }
                continue;
            } else {
                (w.clone(), None)
            }
        } else {
            (w.clone(), None)
        };
        let value = |it: &mut std::iter::Peekable<std::vec::IntoIter<String>>| -> Option<String> {
            attached.clone().or_else(|| it.next())
        };
        match flag.as_str() {
            "-X" | "--request" => method = value(&mut it).map(|m| m.to_uppercase()),
            "-H" | "--header" => {
                if let Some(h) = value(&mut it) {
                    if let Some((k, v)) = h.split_once(':') {
                        headers.push(Kv::new(k.trim(), v.trim()));
                    }
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-ascii" => {
                if let Some(d) = value(&mut it) {
                    if let Some(f) = d.strip_prefix('@').filter(|_| flag != "--data-raw") {
                        skipped.push(format!("{flag} @{f}"));
                    } else {
                        data.push(d);
                    }
                }
            }
            "--data-urlencode" => {
                if let Some(d) = value(&mut it) {
                    data.push(match d.split_once('=') {
                        Some((k, v)) if !k.is_empty() => format!("{k}={}", url_encode(v)),
                        Some((_, v)) => url_encode(v),
                        None => url_encode(&d),
                    });
                }
            }
            "--json" => {
                if let Some(d) = value(&mut it) {
                    data.push(d);
                    json_flag = true;
                }
            }
            "-F" | "--form" => {
                if let Some(d) = value(&mut it) {
                    match d.split_once('=') {
                        Some((k, v)) if !v.starts_with('@') && !v.starts_with('<') => form.push(Kv::new(k, v)),
                        _ => skipped.push(format!("-F {d}")),
                    }
                }
            }
            "-u" | "--user" => user = value(&mut it),
            "-A" | "--user-agent" => {
                if let Some(v) = value(&mut it) {
                    headers.push(Kv::new("User-Agent", v));
                }
            }
            "-b" | "--cookie" => {
                if let Some(v) = value(&mut it) {
                    headers.push(Kv::new("Cookie", v));
                }
            }
            "-e" | "--referer" => {
                if let Some(v) = value(&mut it) {
                    headers.push(Kv::new("Referer", v));
                }
            }
            "--url" => url = value(&mut it),
            "-G" | "--get" => get = true,
            "-I" | "--head" => head = true,
            f if NO_VALUE.contains(&f) => {}
            f if IGNORED_VALUE.contains(&f) => {
                value(&mut it);
            }
            f if f.starts_with('-') => skipped.push(f.to_string()),
            _ => {
                if url.is_none() {
                    url = Some(w.clone());
                }
            }
        }
    }
    let url = url.ok_or("no URL")?;
    let mut r = Request {
        url: if url.contains("://") || url.starts_with("{{") { url } else { format!("http://{url}") },
        ..Default::default()
    };
    let data_joined = data.join("&");
    let has_data = !data.is_empty();
    r.method = method.unwrap_or_else(|| {
        if head {
            "HEAD".into()
        } else if (has_data && !get) || !form.is_empty() {
            "POST".into()
        } else {
            "GET".into()
        }
    });
    if get && has_data {
        let sep = if r.url.contains('?') { '&' } else { '?' };
        r.url = format!("{}{sep}{data_joined}", r.url);
    }
    r.split_query();
    // Authorization header -> Auth tab
    if let Some(i) = headers.iter().position(|h| h.key.eq_ignore_ascii_case("authorization")) {
        let v = headers[i].value.clone();
        if let Some(t) = v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")) {
            r.auth = Auth::Bearer { token: t.trim().to_string() };
            headers.remove(i);
        } else if let Some(b) = v.strip_prefix("Basic ") {
            if let Some((u, p)) = base64_decode(b.trim())
                .and_then(|d| String::from_utf8(d).ok())
                .and_then(|s| s.split_once(':').map(|(a, b)| (a.to_string(), b.to_string())))
            {
                r.auth = Auth::Basic { username: u, password: p };
                headers.remove(i);
            }
        }
    }
    if let Some(u) = user {
        let (a, b) = u.split_once(':').unwrap_or((&u, ""));
        r.auth = Auth::Basic { username: a.into(), password: b.into() };
    }
    let ctype = headers
        .iter()
        .find(|h| h.key.eq_ignore_ascii_case("content-type"))
        .map(|h| h.value.to_lowercase())
        .unwrap_or_default();
    if !form.is_empty() {
        skipped.push("multipart (-F) → x-www-form-urlencoded".into());
        r.body = Body { kind: BodyKind::Form, text: String::new(), form };
    } else if has_data && !get {
        let t = data_joined.trim();
        let is_json = json_flag
            || ctype.contains("json")
            || ((t.starts_with('{') || t.starts_with('[')) && serde_json::from_str::<serde_json::Value>(t).is_ok());
        if is_json {
            let text = serde_json::from_str::<serde_json::Value>(t)
                .ok()
                .and_then(|v| serde_json::to_string_pretty(&v).ok())
                .unwrap_or_else(|| data_joined.clone());
            r.body = Body { kind: BodyKind::Json, text, form: vec![] };
            headers.retain(|h| !(h.key.eq_ignore_ascii_case("content-type") && h.value.eq_ignore_ascii_case("application/json")));
            if json_flag {
                headers.retain(|h| !(h.key.eq_ignore_ascii_case("accept") && h.value.eq_ignore_ascii_case("application/json")));
            }
        } else if ctype.contains("x-www-form-urlencoded") || (ctype.is_empty() && looks_like_form(&data_joined)) {
            let form = data_joined
                .split('&')
                .filter(|s| !s.is_empty())
                .map(|p| {
                    let (k, v) = p.split_once('=').unwrap_or((p, ""));
                    Kv::new(url_decode(k), url_decode(v))
                })
                .collect();
            r.body = Body { kind: BodyKind::Form, text: String::new(), form };
            headers.retain(|h| !(h.key.eq_ignore_ascii_case("content-type") && h.value.to_lowercase().contains("x-www-form-urlencoded")));
        } else {
            r.body = Body { kind: BodyKind::Text, text: data_joined.clone(), form: vec![] };
        }
    }
    r.headers = headers;
    Ok((r, skipped))
}

fn looks_like_form(s: &str) -> bool {
    !s.is_empty()
        && s.split('&').all(|p| {
            p.split_once('=')
                .is_some_and(|(k, _)| !k.is_empty() && !k.contains(char::is_whitespace))
        })
}

/// Quote a word for a POSIX shell.
pub fn quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c)) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A curl command for a prepared (variables replaced) request.
pub fn generate(p: &Prepared) -> String {
    let mut parts = vec![];
    let mut first = String::from("curl");
    if p.method != "GET" || p.body.is_some() {
        if p.method == "HEAD" {
            first.push_str(" -I");
        } else {
            first.push_str(&format!(" -X {}", p.method));
        }
    }
    first.push(' ');
    first.push_str(&quote(&p.url));
    parts.push(first);
    for (k, v) in &p.headers {
        parts.push(format!("-H {}", quote(&format!("{k}: {v}"))));
    }
    if let Some(b) = &p.body {
        parts.push(format!("--data-raw {}", quote(&String::from_utf8_lossy(b))));
    }
    parts.join(" \\\n  ")
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = vec![];
    let mut buf = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        if c == b'=' {
            break;
        }
        let v = B64.iter().position(|&x| x == c)? as u32;
        buf = buf << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        let w = split_words("curl -H 'A: b c' \"x\\\"y\" $'l1\\nl2' a\\ b \\\n --url u").unwrap();
        assert_eq!(w, vec!["curl", "-H", "A: b c", "x\"y", "l1\nl2", "a b", "--url", "u"]);
    }

    #[test]
    fn post_json_bearer() {
        let (r, skipped) = parse(
            "curl -X POST 'http://127.0.0.1:8080/orders?debug=1' \\\n  -H 'Content-Type: application/json' \\\n  -H 'Authorization: Bearer abc' \\\n  --data-raw '{\"item\":\"tea\",\"qty\":2}' -sS",
        )
        .unwrap();
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(r.method, "POST");
        assert_eq!(r.url, "http://127.0.0.1:8080/orders");
        assert_eq!(r.params, vec![Kv::new("debug", "1")]);
        assert_eq!(r.auth, Auth::Bearer { token: "abc".into() });
        assert_eq!(r.body.kind, BodyKind::Json);
        assert!(r.body.text.contains("\"qty\": 2"));
        assert!(r.headers.is_empty());
    }

    #[test]
    fn data_means_post_and_form() {
        let (r, _) = parse("curl localhost:8080/login -d user=lan -d 'pw=a b'").unwrap();
        assert_eq!(r.method, "POST");
        assert_eq!(r.url, "http://localhost:8080/login");
        assert_eq!(r.body.kind, BodyKind::Form);
        assert_eq!(r.body.form[1], Kv::new("pw", "a b"));
    }

    #[test]
    fn basic_user_and_get() {
        let (r, _) = parse("curl -G -u alex:secret https://x.test/s -d q=1 -XGET").unwrap();
        assert_eq!(r.method, "GET");
        assert_eq!(r.params, vec![Kv::new("q", "1")]);
        assert_eq!(r.auth, Auth::Basic { username: "alex".into(), password: "secret".into() });
    }

    #[test]
    fn b64() {
        assert_eq!(base64_encode(b"alex:secret"), "YWxleDpzZWNyZXQ=");
        assert_eq!(base64_decode("YWxleDpzZWNyZXQ=").unwrap(), b"alex:secret");
        assert_eq!(base64_encode(b"ab"), "YWI=");
    }

    #[test]
    fn roundtrip() {
        let p = Prepared {
            method: "POST".into(),
            url: "http://127.0.0.1:8080/o?a=1".into(),
            headers: vec![("Content-Type".into(), "application/json".into()), ("Authorization".into(), "Bearer t".into())],
            body: Some(b"{\"it's\":1}".to_vec()),
            missing: vec![],
        };
        let c = generate(&p);
        let (r, _) = parse(&c).unwrap();
        assert_eq!(r.method, "POST");
        assert_eq!(r.auth, Auth::Bearer { token: "t".into() });
        assert_eq!(r.body.kind, BodyKind::Json);
        assert!(r.body.text.contains("it's"));
    }
}
