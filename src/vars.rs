//! `{{name}}` variables: replaced from the environment when a request is sent.

use std::collections::BTreeMap;
use std::ops::Range;

pub type Vars = BTreeMap<String, String>;

/// Byte ranges of `{{name}}` in `s` (braces included) and the trimmed names.
pub fn spans(s: &str) -> Vec<(Range<usize>, String)> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(a) = s[from..].find("{{") {
        let a = from + a;
        let Some(b) = s[a + 2..].find("}}") else { break };
        let b = a + 2 + b;
        let name = s[a + 2..b].trim();
        // "{{ {{x}}": the inner one counts
        if let Some(inner) = s[a + 2..b].rfind("{{") {
            from = a + 2 + inner;
            continue;
        }
        if !name.is_empty() && !name.contains(char::is_whitespace) {
            out.push((a..b + 2, name.to_string()));
        }
        from = b + 2;
    }
    out
}

/// Replace every known `{{name}}`; unknown ones are left as they are (and listed in `missing`).
/// Variables may refer to other variables (`"url": "{{host}}/v1"`), up to a few levels.
pub fn apply(s: &str, vars: &Vars, missing: &mut Vec<String>) -> String {
    let mut cur = s.to_string();
    for _ in 0..5 {
        let sp = spans(&cur);
        if sp.is_empty() {
            break;
        }
        let mut out = String::with_capacity(cur.len());
        let mut last = 0;
        let mut changed = false;
        for (r, name) in sp {
            out.push_str(&cur[last..r.start]);
            match vars.get(&name) {
                Some(v) => {
                    out.push_str(v);
                    changed = true;
                }
                None => {
                    out.push_str(&cur[r.clone()]);
                }
            }
            last = r.end;
        }
        out.push_str(&cur[last..]);
        cur = out;
        if !changed {
            break;
        }
    }
    for (_, name) in spans(&cur) {
        if !missing.contains(&name) {
            missing.push(name);
        }
    }
    cur
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace() {
        let mut v = Vars::new();
        v.insert("host".into(), "http://127.0.0.1:8080".into());
        v.insert("api".into(), "{{host}}/v1".into());
        let mut miss = vec![];
        assert_eq!(apply("{{api}}/users/{{ id }}", &v, &mut miss), "http://127.0.0.1:8080/v1/users/{{ id }}");
        assert_eq!(miss, vec!["id".to_string()]);
    }

    #[test]
    fn span_list() {
        let s = spans("a {{x}} b {{ y }} {{}} {{z");
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].1, "x");
        assert_eq!(s[1].1, "y");
    }
}
