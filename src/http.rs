//! Sending: variables replaced, then the request runs on a worker thread.
//!
//! Cancel drops the job: its answer is thrown away when it comes. The thread itself ends when
//! the server answers or the timeout is reached (ureq cannot abort a socket from outside).

use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::curl::base64_encode;
use crate::model::{Auth, BodyKind, Request, url_encode};
use crate::vars::{self, Vars};

/// A request with the variables replaced: what goes on the wire.
#[derive(Clone, Debug, PartialEq)]
pub struct Prepared {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// `{{names}}` that no environment defines.
    pub missing: Vec<String>,
}

pub fn prepare(r: &Request, v: &Vars) -> Prepared {
    let mut missing = vec![];
    let mut url = vars::apply(r.url.trim(), v, &mut missing);
    if !url.is_empty() && !url.contains("://") {
        url = format!("http://{url}");
    }
    let query: Vec<String> = r
        .params
        .iter()
        .filter(|p| p.enabled && !p.key.trim().is_empty())
        .map(|p| {
            let k = vars::apply(p.key.trim(), v, &mut missing);
            let val = vars::apply(&p.value, v, &mut missing);
            format!("{}={}", url_encode(&k), url_encode(&val))
        })
        .collect();
    if !query.is_empty() {
        let sep = if url.contains('?') { '&' } else { '?' };
        url = format!("{url}{sep}{}", query.join("&"));
    }
    let mut headers: Vec<(String, String)> = r
        .headers
        .iter()
        .filter(|h| h.enabled && !h.key.trim().is_empty())
        .map(|h| {
            (
                vars::apply(h.key.trim(), v, &mut missing),
                vars::apply(&h.value, v, &mut missing),
            )
        })
        .collect();
    let has = |hs: &[(String, String)], k: &str| hs.iter().any(|(n, _)| n.eq_ignore_ascii_case(k));
    match &r.auth {
        Auth::None => {}
        Auth::Bearer { token } => {
            if !has(&headers, "authorization") {
                let t = vars::apply(token.trim(), v, &mut missing);
                headers.push(("Authorization".into(), format!("Bearer {t}")));
            }
        }
        Auth::Basic { username, password } => {
            if !has(&headers, "authorization") {
                let u = vars::apply(username, v, &mut missing);
                let p = vars::apply(password, v, &mut missing);
                headers.push((
                    "Authorization".into(),
                    format!("Basic {}", base64_encode(format!("{u}:{p}").as_bytes())),
                ));
            }
        }
    }
    let body = match r.body.kind {
        BodyKind::None => None,
        BodyKind::Json | BodyKind::Text => {
            let ct = if r.body.kind == BodyKind::Json { "application/json" } else { "text/plain; charset=utf-8" };
            if !has(&headers, "content-type") {
                headers.push(("Content-Type".into(), ct.into()));
            }
            Some(vars::apply(&r.body.text, v, &mut missing).into_bytes())
        }
        BodyKind::Form => {
            if !has(&headers, "content-type") {
                headers.push(("Content-Type".into(), "application/x-www-form-urlencoded".into()));
            }
            let s: Vec<String> = r
                .body
                .form
                .iter()
                .filter(|f| f.enabled && !f.key.trim().is_empty())
                .map(|f| {
                    format!(
                        "{}={}",
                        url_encode(&vars::apply(f.key.trim(), v, &mut missing)),
                        url_encode(&vars::apply(&f.value, v, &mut missing))
                    )
                })
                .collect();
            Some(s.join("&").into_bytes())
        }
    };
    Prepared {
        method: r.method.trim().to_uppercase(),
        url,
        headers,
        body,
        missing,
    }
}

#[derive(Clone, Debug)]
pub struct Response {
    pub status: u16,
    pub reason: String,
    pub version: String,
    pub elapsed: Duration,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Final URL (after redirects).
    pub url: String,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub struct Options {
    pub timeout: Duration,
    pub follow_redirects: bool,
    pub max_body: u64,
}

/// What came back from a send: the answer (or why not), what went on the wire, and what the
/// scripts did.
pub struct Outcome {
    pub result: Result<Response, String>,
    pub prepared: Prepared,
    pub reports: Vec<crate::script::Report>,
}

/// A request on its way.
pub struct Job {
    pub started: Instant,
    /// What is expected to go out (scripts may still change it).
    pub prepared: Prepared,
    rx: mpsc::Receiver<Outcome>,
}

impl Job {
    /// `Some` once the answer (or the error) is there.
    pub fn poll(&self) -> Option<Outcome> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Outcome {
                result: Err("worker thread stopped".into()),
                prepared: self.prepared.clone(),
                reports: vec![],
            }),
        }
    }
}

/// Send on a worker thread: pre-request script, the request, post-response script.
pub fn send(req: Request, vars: Vars, opts: Options, ctx: egui::Context) -> Job {
    let (tx, rx) = mpsc::channel();
    let job = Job {
        started: Instant::now(),
        prepared: prepare(&req, &vars),
        rx,
    };
    std::thread::Builder::new()
        .name("wapi-send".into())
        .spawn(move || {
            let _ = tx.send(pipeline(req, vars, &opts));
            ctx.request_repaint();
        })
        .expect("thread");
    job
}

fn pipeline(mut req: Request, mut vars: Vars, opts: &Options) -> Outcome {
    use crate::script::{self, Phase};
    let mut reports = vec![];
    let apply_set = |vars: &mut Vars, rep: &script::Report| {
        for (k, v) in &rep.set {
            match v {
                Some(v) => vars.insert(k.clone(), v.clone()),
                None => vars.remove(k),
            };
        }
    };
    let pre = req.scripts.pre.clone();
    if !pre.trim().is_empty() {
        let rep = script::run(Phase::Pre, &pre, &vars, script::request_value(&req), None);
        apply_set(&mut vars, &rep);
        if let Some(o) = &rep.request {
            script::apply_request(&mut req, o);
        }
        let failed = rep.error.clone();
        reports.push(rep);
        if let Some(e) = failed {
            return Outcome {
                result: Err(tr!("script.pre_failed", e = e)),
                prepared: prepare(&req, &vars),
                reports,
            };
        }
    }
    let p = prepare(&req, &vars);
    let result = run(&p, opts);
    let post = req.scripts.post.clone();
    if let (Ok(resp), false) = (&result, post.trim().is_empty()) {
        let rep = script::run(Phase::Post, &post, &vars, script::request_value(&req), Some(script::response_value(resp)));
        reports.push(rep);
    }
    Outcome { result, prepared: p, reports }
}

fn run(p: &Prepared, o: &Options) -> Result<Response, String> {
    use ureq::ResponseExt;
    if p.url.is_empty() {
        return Err(tr!("err.no_url"));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(o.timeout))
        .http_status_as_error(false)
        .max_redirects(if o.follow_redirects { 10 } else { 0 })
        .max_redirects_will_error(false)
        .allow_non_standard_methods(true)
        .user_agent(concat!("wapi/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut b = ureq::http::Request::builder().method(p.method.as_str()).uri(p.url.as_str());
    for (k, v) in &p.headers {
        b = b.header(k.as_str(), v.as_str());
    }
    let start = Instant::now();
    let res = match &p.body {
        Some(body) => agent.run(b.body(body.clone()).map_err(|e| e.to_string())?),
        None => agent.run(b.body(()).map_err(|e| e.to_string())?),
    };
    let resp = res.map_err(describe)?;
    let status = resp.status();
    let version = format!("{:?}", resp.version());
    let url = resp.get_uri().to_string();
    let headers = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let body = resp
        .into_body()
        .with_config()
        .limit(o.max_body)
        .read_to_vec()
        .map_err(describe)?;
    Ok(Response {
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or("").to_string(),
        version,
        elapsed: start.elapsed(),
        headers,
        body,
        url,
    })
}

fn describe(e: ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => tr!("err.timeout"),
        ureq::Error::HostNotFound => tr!("err.host"),
        ureq::Error::ConnectionFailed => tr!("err.connect"),
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => tr!("err.refused"),
        ureq::Error::BodyExceedsLimit(n) => tr!("err.too_big", n = crate::fmt_size(n as usize)),
        e => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Body, Kv};

    #[test]
    fn prepare_all() {
        let mut v = Vars::new();
        v.insert("host".into(), "127.0.0.1:8080".into());
        v.insert("token".into(), "T0K".into());
        let r = Request {
            method: "post".into(),
            url: "{{host}}/orders".into(),
            params: vec![Kv::new("q", "a b"), Kv { key: "off".into(), value: "1".into(), enabled: false }],
            headers: vec![Kv::new("X-Trace", "{{nope}}")],
            auth: Auth::Bearer { token: "{{token}}".into() },
            body: Body { kind: BodyKind::Json, text: "{\"t\":\"{{token}}\"}".into(), form: vec![] },
            ..Default::default()
        };
        let p = prepare(&r, &v);
        assert_eq!(p.method, "POST");
        assert_eq!(p.url, "http://127.0.0.1:8080/orders?q=a%20b");
        assert!(p.headers.contains(&("Authorization".into(), "Bearer T0K".into())));
        assert!(p.headers.contains(&("Content-Type".into(), "application/json".into())));
        assert_eq!(p.body.as_deref(), Some(&b"{\"t\":\"T0K\"}"[..]));
        assert_eq!(p.missing, vec!["nope".to_string()]);
    }
}
