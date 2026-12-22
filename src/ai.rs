//! The local AI, asked through a server on this machine (OpenAI-style API).
//! Optional: nothing else in rtide needs it. `aio.toml` lists no network
//! host, so aio refuses any address but this machine's.
use crate::promise::{self, Promise};
use aio::serde_json::{Value, json};
use std::io::BufRead;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const URL: &str = "http://127.0.0.1:7844/v1";
/// What a new user gets: the server picks the machine's best model for code.
pub const MODEL: &str = "text.code";
/// Tries of one job: a model that hasn't got there by then won't.
pub const TRIES: usize = 6;

/// One turn of a talk: `system`, `user` or `assistant`, and its text.
pub type Turn = (&'static str, String);

/// The models the server offers for text; `None`: it isn't running. Blocking.
pub fn models(url: &str) -> Option<Vec<String>> {
    let cfg = aio::ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(3))).build();
    let mut got = aio::capabilities::agent("the local AI", cfg).get(format!("{url}/models")).call().ok()?;
    let v: Value = aio::serde_json::from_str(&got.body_mut().read_to_string().ok()?).ok()?;
    let ids = v["data"].as_array()?.iter().filter_map(|m| m["id"].as_str());
    Some(ids.filter(|id| !["vision.", "speech.", "image.", "video."].iter().any(|p| id.starts_with(p))).map(String::from).collect())
}

/// The model's answer. Blocking, as long as it takes: the server queues it.
/// `stop` ends it within a moment (the server drops a call whose caller hung up);
/// `heard` gets how much it has thought and said so far.
pub fn ask(url: &str, model: &str, talk: &[Turn], stop: &AtomicBool, heard: impl Fn(usize, usize)) -> Result<String, String> {
    let messages: Vec<Value> = talk.iter().map(|(role, text)| json!({ "role": role, "content": text })).collect();
    let body = json!({ "model": model, "messages": messages, "stream": true }).to_string();
    let cfg = aio::ureq::Agent::config_builder().http_status_as_error(false).timeout_connect(Some(Duration::from_secs(5))).build();
    let sent = aio::capabilities::agent("the local AI", cfg)
        .post(format!("{url}/chat/completions"))
        .header("content-type", "application/json")
        // Only a name: it shows in the server's list of apps.
        .header("authorization", "Bearer rtide")
        .send(body);
    let mut got = sent.map_err(|e| format!("the local AI server didn't answer: {e}"))?;
    if !got.status().is_success() {
        let text = got.body_mut().read_to_string().unwrap_or_default();
        return Err(format!("the local AI server refused: {}", said_wrong(&text).unwrap_or(text)));
    }
    let (mut out, mut thought) = (String::new(), 0);
    for line in std::io::BufReader::new(got.into_body().into_reader()).lines() {
        if stop.load(Ordering::Relaxed) {
            return Err("Stopped".into());
        }
        let line = line.map_err(|e| format!("The answer broke off: {e}"))?;
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
        if data == "[DONE]" {
            break;
        }
        if let Some(e) = said_wrong(data) {
            return Err(format!("local AI server: {e}"));
        }
        let v: Value = aio::serde_json::from_str(data).unwrap_or_default();
        let d = &v["choices"][0]["delta"];
        thought += d["reasoning_content"].as_str().map_or(0, str::len);
        out.push_str(d["content"].as_str().unwrap_or(""));
        heard(thought, out.len());
    }
    let out = out.rsplit_once("</think>").map_or(out.as_str(), |(_, rest)| rest).trim().to_string();
    if out.is_empty() { Err("The model gave no answer.".into()) } else { Ok(out) }
}

fn said_wrong(json: &str) -> Option<String> {
    let v: Value = aio::serde_json::from_str(json).ok()?;
    let e = v.get("error")?;
    Some(e["message"].as_str().or(e.as_str()).unwrap_or("it failed").to_string())
}

/// A promise as the model sees it.
fn shown(p: &Promise, body: &str) -> String {
    let docs: String = p.docs.lines().map(|l| format!("/// {l}\n")).collect();
    let contract: String = p.clauses.iter().map(|c| format!("    {} {{ {} }}\n", promise::head(c), c.text.trim())).collect();
    let basis: String = p.basis.iter().map(|(_, t)| format!("{t}\n")).collect();
    let marks: String = p.marks.iter().map(|m| format!("#[{m}]\n")).collect();
    format!("{docs}{marks}{}\n{contract}{body}\n\nWhat it is built on:\n{}", p.sig, if basis.is_empty() { "nothing of the project's own" } else { basis.trim_end() })
}

const NOTATION: &str = "In Rattle's contracts ≡ is equality, ≢ its opposite, × is and, ⊎ is or, → is implies, ℕ is a natural number (minus stops at 0), \
`result` is the return value, x.now is what a & points to, x.old and x.new are a &mut before and after, a Vec or slice is a list, \
#[total] means it always ends and never panics.";

/// Asks what a promise means, in everyday words.
pub fn explain(p: &Promise, body: &str) -> Vec<Turn> {
    vec![
        ("system", format!("You explain the contract of a Rattle function to a person who can't read formal logic. {NOTATION} Answer in plain text, no headings or markup, short sentences: first what the contract guarantees, then what it does NOT guarantee although a reader might think so. Judge the contract alone: the code may do more than it promises. At most 6 sentences.")),
        ("user", shown(p, body)),
    ]
}

/// Asks for a contract that says `wish`.
pub fn draft(p: &Promise, body: &str, wish: &str, skill: &str) -> Vec<Turn> {
    vec![
        ("system", format!("You write contracts for Rattle functions. {NOTATION}\nAnswer with the clauses only (requires and ensures), as they stand between the signature and the body, in one code block. No code, no explanation. Say exactly what the person asks, no weaker. Use only names from the prelude, the function's arguments, `result`, and definitions shown to you.\n\nThe guide:\n{skill}")),
        ("user", format!("{}\n\nWhat it should promise: {wish}", shown(p, body))),
    ]
}

/// Asks for code and proofs that keep the contract. `files`: the crate's
/// proofs, by path; `said`: what Rattle says of it now.
pub fn write(p: &Promise, source: &str, files: &[(String, String)], said: &str, skill: &str) -> Vec<Turn> {
    let proofs: String = files.iter().map(|(f, t)| format!("=== {f}\n{t}\n")).collect();
    vec![
        ("system", format!("You make a Rattle function keep its contract. You may change only that function's body and the files in proofs/. The contract, every other function and specs/ are fixed: a person approved them, and an answer that touches them is thrown away. If the code is right, change only the proofs: a loop usually needs its invariant in proofs/Invariants.antt. Never add a check to the code just to make a goal go away: a check that can't fail hides the missing proof. Change the code only to mend a real mistake.\n\nAnswer with the parts you change, each after a line of its own, and nothing else:\n=== BODY\n{{ the function's whole new body, braces included }}\n=== proofs/Lib.antt\nthat file's whole new text\n\nThe guide:\n{skill}")),
        ("user", format!("Make `{}` keep its contract.\n\n=== {}\n{source}\n{proofs}\nRattle says:\n{}", p.id, p.path, short(said))),
    ]
}

/// The next turn after a try that failed.
pub fn again(said: &str) -> Turn {
    ("user", format!("Not yet. Rattle says:\n{}\n\nAnswer again with every part you change, whole.", short(said)))
}

/// An answer's end is what matters least: errors come first.
fn short(t: &str) -> String {
    let cut: String = t.chars().take(9000).collect();
    if cut.len() < t.len() { format!("{cut}\n(more left out)") } else { cut }
}

/// The text in the first code block, or all of it.
fn unfenced(t: &str) -> String {
    let Some(at) = t.find("```") else { return t.trim().to_string() };
    let rest = &t[at + 3..];
    let rest = rest.split_once('\n').map_or("", |(_, r)| r);
    rest.split("```").next().unwrap_or(rest).trim_end().trim_start_matches('\n').to_string()
}

/// The clauses of a `draft` answer, each line indented as contracts are.
pub fn clauses(answer: &str) -> Result<String, String> {
    let t = unfenced(answer);
    let ok = t.trim_start().starts_with("requires") || t.trim_start().starts_with("ensures");
    if !ok || t.contains("fn ") {
        return Err("The model didn't answer with clauses.".into());
    }
    Ok(t.lines().filter(|l| !l.trim().is_empty()).map(|l| format!("    {}", l.trim())).collect::<Vec<_>>().join("\n"))
}

/// The parts of a `write` answer: (`BODY` or a file, text).
pub fn parts(answer: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for line in answer.lines() {
        if let Some(name) = line.trim().strip_prefix("=== ") {
            out.push((name.trim().trim_matches('`').to_string(), String::new()));
        } else if let Some((_, t)) = out.last_mut() {
            t.push_str(line);
            t.push('\n');
        }
    }
    out.into_iter().map(|(n, t)| (n, format!("{}\n", unfenced(&t)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn answers_are_read_with_or_without_fences() {
        assert_eq!(clauses("Sure:\n```rattle\nensures { result ≡ x }\n  requires { x < 9 }\n```\n").unwrap(), "    ensures { result ≡ x }\n    requires { x < 9 }");
        assert!(clauses("I can't").is_err() && clauses("```\nensures { ⊤ }\nfn f() {}\n```").is_err());
        let p = parts("Here:\n=== BODY\n```rattle\n{\n    1\n}\n```\n=== proofs/Lib.antt\nfrom a use b\n");
        assert_eq!(p, [("BODY".to_string(), "{\n    1\n}\n".to_string()), ("proofs/Lib.antt".into(), "from a use b\n".into())]);
        assert!(parts("nothing").is_empty());
    }

    /// A local AI server played on loopback: one answer, then it is gone.
    fn played(answer: &'static str) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (mut got, mut buf) = (vec![], [0u8; 4096]);
            loop {
                let n = s.read(&mut buf).unwrap();
                got.extend(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_lowercase();
                let (Some(head), len) = (text.find("\r\n\r\n"), text.split("content-length: ").nth(1).and_then(|t| t.split("\r\n").next()?.parse::<usize>().ok()).unwrap_or(0)) else { continue };
                if got.len() >= head + 4 + len {
                    break;
                }
            }
            s.write_all(answer.as_bytes()).unwrap();
        });
        url
    }

    #[test]
    fn a_streamed_answer_comes_whole() {
        let url = played("HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-type: text/event-stream\r\n\r\n: queue 1\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"<think>hm</think>He\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"llo\"}}]}\n\ndata: [DONE]\n\n");
        assert_eq!(ask(&url, "m", &[("user", "hi".into())], &AtomicBool::new(false), |_, _| {}).unwrap(), "Hello");
        let url = played("HTTP/1.1 200 OK\r\nconnection: close\r\n\r\ndata: {\"choices\":[]}\n\n");
        assert_eq!(ask(&url, "m", &[], &AtomicBool::new(true), |_, _| {}).unwrap_err(), "Stopped");
        let url = played("HTTP/1.1 503 Busy\r\nconnection: close\r\ncontent-length: 30\r\n\r\n{\"error\":{\"message\":\"no GPU\"}}");
        assert_eq!(ask(&url, "m", &[], &AtomicBool::new(false), |_, _| {}).unwrap_err(), "the local AI server refused: no GPU");
    }

    #[test]
    fn no_server_is_no_models() {
        assert_eq!(models("http://127.0.0.1:9/v1"), None);
        let url = played("HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: 68\r\n\r\n{\"data\":[{\"id\":\"text.code\"},{\"id\":\"vision.read\"},{\"id\":\"llama/x\"}]}  ");
        assert_eq!(models(&url).unwrap(), ["text.code", "llama/x"]);
    }
}
