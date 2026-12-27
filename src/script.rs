//! Pre-request and post-response scripts, in JavaScript (QuickJS), with a Postman-like `pm`.
//!
//! A script sees the request (and, after the answer, the response), can read and set
//! variables, change the request before it goes, write to the console and run tests:
//!
//! ```js
//! pm.test("status 200", () => pm.response.to.have.status(200));
//! pm.environment.set("token", pm.response.json().token);
//! ```
//!
//! Data goes in and out as JSON; the whole `pm` object is written in JavaScript (PRELUDE).
//! Each run gets a fresh engine with a time limit and a memory limit.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::http::Response;
use crate::model::{BodyKind, Kv, Request};
use crate::vars::Vars;

pub const TIME_LIMIT: Duration = Duration::from_secs(5);
const MEMORY_LIMIT: usize = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Pre,
    Post,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Test {
    pub name: String,
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ReqOut {
    pub method: String,
    pub url: String,
    pub headers: Vec<KvOut>,
    pub body: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct KvOut {
    pub key: String,
    pub value: String,
}

/// What one script did.
#[derive(Clone, Debug)]
pub struct Report {
    pub phase: Phase,
    /// (level, text): log, info, warn, error.
    pub logs: Vec<(String, String)>,
    pub tests: Vec<Test>,
    /// Variables set (`Some`) or removed (`None`), in order.
    pub set: Vec<(String, Option<String>)>,
    /// The request as the script left it (pre-request only).
    pub request: Option<ReqOut>,
    pub error: Option<String>,
    pub elapsed: Duration,
}

#[derive(Deserialize)]
struct Out {
    #[serde(default)]
    logs: Vec<(String, String)>,
    #[serde(default)]
    tests: Vec<Test>,
    #[serde(default)]
    set: Vec<(String, Option<String>)>,
    #[serde(default)]
    request: Option<ReqOut>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    line: Option<u32>,
}

const PRELUDE: &str = include_str!("prelude.js");

/// The request as scripts see it: variables not replaced yet, query in the URL.
pub fn request_value(r: &Request) -> Value {
    let mut url = r.url.trim().to_string();
    let q: Vec<String> = r
        .params
        .iter()
        .filter(|p| p.enabled && !p.key.trim().is_empty())
        .map(|p| format!("{}={}", p.key.trim(), p.value))
        .collect();
    if !q.is_empty() {
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str(&q.join("&"));
    }
    let headers: Vec<Value> = r
        .headers
        .iter()
        .filter(|h| h.enabled && !h.key.trim().is_empty())
        .map(|h| json!({"key": h.key.trim(), "value": h.value}))
        .collect();
    let (mode, raw) = match r.body.kind {
        BodyKind::None => ("none", String::new()),
        BodyKind::Json | BodyKind::Text => ("raw", r.body.text.clone()),
        BodyKind::Form => (
            "urlencoded",
            r.body
                .form
                .iter()
                .filter(|f| f.enabled && !f.key.is_empty())
                .map(|f| format!("{}={}", f.key, f.value))
                .collect::<Vec<_>>()
                .join("&"),
        ),
    };
    json!({"name": r.name, "method": r.method, "url": url, "headers": headers, "body": {"mode": mode, "raw": raw}})
}

/// Put what a pre-request script changed back into the request (for this send only).
pub fn apply_request(r: &mut Request, o: &ReqOut) {
    let before = request_value(r);
    r.method = o.method.trim().to_uppercase();
    if before["url"].as_str() != Some(o.url.as_str()) {
        r.url = o.url.clone();
        r.params.clear();
        r.split_query();
    }
    r.headers = o.headers.iter().map(|h| Kv::new(h.key.clone(), h.value.clone())).collect();
    if let Some(b) = &o.body {
        if before["body"]["raw"].as_str() != Some(b.as_str()) {
            if r.body.kind == BodyKind::Form || r.body.kind == BodyKind::None {
                let t = b.trim_start();
                r.body.kind = if t.starts_with('{') || t.starts_with('[') { BodyKind::Json } else { BodyKind::Text };
            }
            r.body.text = b.clone();
        }
    }
}

pub fn response_value(r: &Response) -> Value {
    json!({
        "code": r.status,
        "status": r.reason,
        "responseTime": r.elapsed.as_millis() as u64,
        "responseSize": r.body.len(),
        "headers": r.headers.iter().map(|(k, v)| json!({"key": k, "value": v})).collect::<Vec<_>>(),
        "body": String::from_utf8_lossy(&r.body),
    })
}

/// Run one script. Never panics: problems end up in `Report::error`.
pub fn run(phase: Phase, src: &str, vars: &Vars, request: Value, response: Option<Value>) -> Report {
    let start = Instant::now();
    let input = json!({
        "phase": match phase { Phase::Pre => "prerequest", Phase::Post => "test" },
        "vars": vars,
        "request": request,
        "response": response,
    });
    let mut rep = Report {
        phase,
        logs: vec![],
        tests: vec![],
        set: vec![],
        request: None,
        error: None,
        elapsed: Duration::ZERO,
    };
    match eval(src, &input.to_string(), start) {
        Ok(s) => match serde_json::from_str::<Out>(&s) {
            Ok(o) => {
                rep.logs = o.logs;
                rep.tests = o.tests;
                rep.set = o.set;
                rep.request = o.request;
                rep.error = match (o.error, o.line) {
                    (Some(e), Some(n)) => Some(format!("{e} ({})", tr!("script.line", n = n))),
                    (e, _) => e,
                };
            }
            Err(e) => rep.error = Some(e.to_string()),
        },
        Err(e) => rep.error = Some(e),
    }
    if rep.error.as_deref().is_some_and(|e| e.contains("interrupted")) {
        rep.error = Some(tr!("script.too_long", s = TIME_LIMIT.as_secs()));
    }
    rep.elapsed = start.elapsed();
    rep
}

fn eval(src: &str, input: &str, start: Instant) -> Result<String, String> {
    use rquickjs::{Context, Runtime};
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    rt.set_memory_limit(MEMORY_LIMIT);
    rt.set_interrupt_handler(Some(Box::new(move || start.elapsed() > TIME_LIMIT)));
    let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
    ctx.with(|ctx| {
        let fail = |e: rquickjs::Error| -> String {
            if e.is_exception() {
                let v = ctx.catch();
                if let Some(ex) = v.as_exception() {
                    return ex.message().unwrap_or_else(|| "exception".into());
                }
                return v.as_string().and_then(|s| s.to_string().ok()).unwrap_or_else(|| format!("{v:?}"));
            }
            e.to_string()
        };
        let g = ctx.globals();
        g.set("__input", input).map_err(fail)?;
        g.set("__src", src).map_err(fail)?;
        ctx.eval::<(), _>(PRELUDE).map_err(fail)?;
        ctx.eval::<String, _>("__run()").map_err(fail)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars() -> Vars {
        let mut v = Vars::new();
        v.insert("host".into(), "http://127.0.0.1:1".into());
        v
    }

    #[test]
    fn pre_sets_vars_and_changes_request() {
        let r = Request { method: "GET".into(), url: "{{host}}/a".into(), ..Default::default() };
        let rep = run(
            Phase::Pre,
            r#"
            pm.environment.set("stamp", 42);
            pm.variables.set("who", "lan");
            pm.request.headers.add({ key: "X-Who", value: "{{who}}" });
            pm.request.url = pm.request.url + "?b=1";
            console.log("host is", pm.environment.get("host"), { n: 1 });
            "#,
            &vars(),
            request_value(&r),
            None,
        );
        assert_eq!(rep.error, None);
        assert_eq!(rep.set, vec![("stamp".into(), Some("42".into())), ("who".into(), Some("lan".into()))]);
        assert_eq!(rep.logs, vec![("log".into(), "host is http://127.0.0.1:1 {\"n\":1}".into())]);
        let mut r2 = r.clone();
        apply_request(&mut r2, rep.request.as_ref().unwrap());
        assert_eq!(r2.url, "{{host}}/a");
        assert_eq!(r2.params, vec![Kv::new("b", "1")]);
        assert_eq!(r2.headers, vec![Kv::new("X-Who", "{{who}}")]);
    }

    #[test]
    fn post_tests_and_json() {
        let resp = Response {
            status: 201,
            reason: "Created".into(),
            version: "HTTP/1.1".into(),
            elapsed: Duration::from_millis(12),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: br#"{"token":"abc","items":[1,2,3]}"#.to_vec(),
            url: String::new(),
        };
        let rep = run(
            Phase::Post,
            r#"
            const j = pm.response.json();
            pm.test("created", () => pm.response.to.have.status(201));
            pm.test("is ok", () => pm.expect(pm.response.code).to.be.below(300));
            pm.test("three items", () => pm.expect(j.items).to.have.lengthOf(3));
            pm.test("wrong", () => pm.expect(j.token).to.equal("xyz"));
            pm.test("header", () => pm.expect(pm.response.headers.get("content-type")).to.include("json"));
            pm.test("not", () => pm.expect(j.items).to.not.include(9));
            pm.environment.set("token", j.token);
            pm.environment.unset("old");
            "#,
            &vars(),
            json!({}),
            Some(response_value(&resp)),
        );
        assert_eq!(rep.error, None);
        let oks: Vec<bool> = rep.tests.iter().map(|t| t.ok).collect();
        assert_eq!(oks, vec![true, true, true, false, true, true], "{:?}", rep.tests);
        assert!(rep.tests[3].error.as_deref().unwrap().contains("xyz"));
        assert_eq!(rep.set, vec![("token".into(), Some("abc".into())), ("old".into(), None)]);
    }

    #[test]
    fn errors_and_time_limit() {
        let rep = run(Phase::Pre, "this is not js", &vars(), json!({}), None);
        assert!(rep.error.is_some());
        let rep = run(Phase::Pre, "let a = 1;\nthrow new Error('stop here')", &vars(), json!({}), None);
        assert_eq!(rep.error.as_deref(), Some("stop here (line 2)"));
        let rep = run(Phase::Pre, "let a = 1;\nlet b = ;", &vars(), json!({}), None);
        assert!(rep.error.as_deref().unwrap().ends_with("(line 2)"), "{:?}", rep.error);
        let t = Instant::now();
        let rep = run(Phase::Pre, "while (true) {}", &vars(), json!({}), None);
        assert!(rep.error.is_some());
        assert!(t.elapsed() < TIME_LIMIT + Duration::from_secs(2));
    }
}
