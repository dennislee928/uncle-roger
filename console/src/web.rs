//! The page itself. Other sites must not be able to read it or submit to it, so
//! every request needs the right Host and the token printed at start.

use crate::Node;
use std::io::Read;
use tiny_http::{Header, Method, Request, Response, Server};
use uncle_contracts::admin::{Act, Item, Reply};

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// A form that signs one action when submitted.
fn form(token: &str, act: Act, id: &str, label: &str, note: Option<&str>) -> String {
    let field = match note {
        // Fixed note, nothing to type.
        Some(n) => format!("<input type=hidden name=note value=\"{}\">", escape(n)),
        None => "<input name=note required placeholder=\"理由\">".into(),
    };
    format!(
        "<form method=post action=/act><input type=hidden name=t value={token}>\
         <input type=hidden name=act value={}><input type=hidden name=id value=\"{}\">\
         {field}<button>{label}</button></form>",
        act.name(),
        escape(id)
    )
}

fn row(item: &Item, forms: String) -> String {
    format!(
        "<li><b>{}</b> <code>{}</code> 病人 <code>{}</code>（{}）<br>{}{forms}</li>",
        escape(&item.kind),
        escape(&item.id),
        escape(&item.patient_code),
        escape(&item.occurred_at),
        escape(&item.summary),
    )
}

fn page(token: &str, staff: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=zh-Hant><meta charset=utf-8><title>值班</title>\
         <style>body{{font:15px/1.5 system-ui;max-width:46rem;margin:2rem auto;padding:0 1rem}}\
         form{{display:inline-block;margin:.2rem .4rem .2rem 0}}li{{margin:.6rem 0}}</style>\
         <h1>值班：{}</h1><p><a href=\"/?t={token}\">重新整理</a></p>{body}</html>",
        escape(staff)
    )
}

fn lists(token: &str, reply: Reply) -> String {
    let Reply::Lists {
        unacknowledged,
        reviews,
        events,
        followups,
    } = reply
    else {
        return "<p>節點回覆不符預期。</p>".into();
    };
    let section = |title: &str, rows: Vec<String>| {
        let rows = if rows.is_empty() {
            "<li>無</li>".into()
        } else {
            rows.concat()
        };
        format!("<h2>{title}</h2><ul>{rows}</ul>")
    };
    let alerts = unacknowledged
        .iter()
        .map(|a| {
            format!(
                "<li>{} <code>{}</code> {}</li>",
                escape(&a.kind),
                escape(&a.id),
                form(token, Act::Ack, &a.id, "確認收到", Some(&a.kind))
            )
        })
        .collect();
    let reviews = reviews
        .iter()
        .map(|r| row(r, form(token, Act::Escalate, &r.id, "升級", None)))
        .collect();
    let events = events
        .iter()
        .map(|e| row(e, form(token, Act::Unseal, &e.id, "解封聯絡方式", None)))
        .collect();
    let followups = followups
        .iter()
        .map(|id| {
            format!(
                "<li><code>{}</code> {}</li>",
                escape(id),
                form(token, Act::Followup, id, "覆核", None)
            )
        })
        .collect();
    [
        section("未確認警示", alerts),
        section("待審閱", reviews),
        section("危機事件", events),
        section("待覆核的解封", followups),
    ]
    .concat()
}

fn act(node: &Node, body: &str) -> Option<String> {
    let mut act = None;
    let (mut id, mut note) = (String::new(), String::new());
    for (k, v) in form_urlencoded::parse(body.as_bytes()) {
        match k.as_ref() {
            "act" => {
                act = serde_json::from_value(serde_json::Value::String(v.into_owned())).ok();
            }
            "id" => id = v.into_owned(),
            "note" => note = v.into_owned(),
            _ => {}
        }
    }
    Some(match node.act(act?, &id, &note) {
        Ok(Reply::Done(text)) => escape(&text),
        Ok(Reply::Error(e)) => format!("節點拒絕：{}", escape(&e)),
        _ => "無法連到節點。".into(),
    })
}

fn has_token(encoded: &str, token: &str) -> bool {
    form_urlencoded::parse(encoded.as_bytes()).any(|(k, v)| k == "t" && v == token)
}

fn respond(node: &Node, host: &str, token: &str, request: &mut Request) -> (u16, String) {
    let right_host = request
        .headers()
        .iter()
        .any(|h| h.field.equiv("Host") && h.value.as_str() == host);
    if !right_host {
        return (403, "forbidden".into());
    }
    let url = request.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    match (request.method(), path) {
        (Method::Get, "/") if has_token(query, token) => {
            let body = node
                .list()
                .map_or_else(|_| "<p>無法連到節點。</p>".into(), |r| lists(token, r));
            (200, page(token, &node.staff, &body))
        }
        (Method::Post, "/act") => {
            let mut body = String::new();
            let read = request.as_reader().take(8192).read_to_string(&mut body);
            if read.is_err() || !has_token(&body, token) {
                return (403, "forbidden".into());
            }
            match act(node, &body) {
                Some(result) => (200, page(token, &node.staff, &format!("<p>{result}</p>"))),
                None => (400, "bad request".into()),
            }
        }
        _ => (403, "forbidden".into()),
    }
}

/// `server` must be bound to loopback.
pub fn serve(server: &Server, node: &Node, token: &str) -> anyhow::Result<()> {
    let addr = server
        .server_addr()
        .to_ip()
        .filter(|a| a.ip().is_loopback())
        .ok_or_else(|| anyhow::anyhow!("the console only listens on loopback"))?;
    let host = addr.to_string();
    for mut request in server.incoming_requests() {
        let (status, body) = respond(node, &host, token, &mut request);
        let mut response = Response::from_string(body).with_status_code(status);
        for (name, value) in [
            ("Content-Type", "text/html; charset=utf-8"),
            ("Cache-Control", "no-store"),
            ("Referrer-Policy", "no-referrer"),
            (
                "Content-Security-Policy",
                "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'",
            ),
        ] {
            if let Ok(h) = Header::from_bytes(name, value) {
                response.add_header(h);
            }
        }
        let _ = request.respond(response);
    }
    Ok(())
}
