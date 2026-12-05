//! `damage-lab calc`: asks the community damage calculator for the calculator observations (phase 5 D92).
//!
//! The form is built from the observation (monster, class, level, distance, weapon, upgrade, skill) plus its `form`
//! table (buffs, shells, fairy, ...). Each answer is cached on disk outside the repositories by the hash of the form,
//! so a case is asked once; a request goes through `curl` (a child process: no network dependency here), at most one
//! every 5 s. Never run from CI or tests: `check` reads only the recorded numbers. With `--write`, the numbers read go
//! into the observation's `observed` line.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::case::{EvidenceFile, Observation, Observed, Source};

/// The calculator's page and its answer.
const PAGE: &str = "https://nosapki.com/fr/calculators/dmg_pve";

/// The least time between two requests.
const PACE: Duration = Duration::from_millis(5200);

/// The form of an observation, sorted by field name.
#[must_use]
pub fn form(observation: &Observation) -> BTreeMap<String, String> {
    let mut form = BTreeMap::new();
    let mut put = |key: &str, value: String| {
        form.insert(key.to_owned(), value);
    };
    put("monster_id", observation.target.vnum.unwrap_or(0).to_string());
    put("class", observation.attacker.class.to_string());
    put("gender", "0".to_owned());
    put("level", observation.attacker.level.to_string());
    put("distance", observation.distance.to_string());
    if let Some([min, max]) = observation.attacker.weapon {
        put("equipments[0]", "any".to_owned());
        put("weapon_attack[0][min]", min.to_string());
        put("weapon_attack[0][max]", max.to_string());
        if observation.attacker.upgrade > 0 {
            put("weapon_plus[0]", observation.attacker.upgrade.to_string());
        }
    }
    if let Some(vnum) = observation.skill.vnum {
        put("skill", vnum.to_string());
    }
    for (key, value) in &observation.form {
        form.insert(key.clone(), value.clone());
    }
    form
}

/// `application/x-www-form-urlencoded`, every byte but letters, digits and `_.-~` escaped, spaces as `+`.
#[must_use]
pub fn encode(form: &BTreeMap<String, String>) -> String {
    let escape = |text: &str| {
        let mut out = String::new();
        for byte in text.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => out.push(char::from(byte)),
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{byte:02X}")),
            }
        }
        out
    };
    form.iter()
        .map(|(key, value)| format!("{}={}", escape(key), escape(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// The cache key of a request body: FNV-1a, 64 bits, in hex.
#[must_use]
pub fn key(body: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in body.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The rows of an answer's HTML: each row's least and most damage and its label (`-` for the plain hit, the proc's
/// text for the others).
#[must_use]
pub fn rows(html: &str) -> Vec<(Observed, String)> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("dmg_min_max\">") {
        rest = &rest[start + "dmg_min_max\">".len()..];
        let Some(end) = rest.find("</div>") else { break };
        let numbers: Vec<i32> = rest[..end]
            .split('~')
            .filter_map(|part| {
                part.chars()
                    .filter(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .ok()
            })
            .collect();
        rest = &rest[end..];
        let label = rest
            .find("dmg_bonuses\">")
            .map(|at| {
                let after = &rest[at + "dmg_bonuses\">".len()..];
                let text = after.split("</div>").next().unwrap_or("");
                strip_tags(text)
            })
            .unwrap_or_default();
        if let [min, max] = numbers[..] {
            out.push((Observed { min, max }, label));
        }
    }
    out
}

fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' => {
                inside = false;
                out.push(' ');
            }
            c if !inside => out.push(c),
            _ => {}
        }
    }
    let text = out.split_whitespace().collect::<Vec<_>>().join(" ");
    text.replace("&#039;", "'")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

/// Where answers are cached: `NOSVIBE_CALC_CACHE`, else `~/.cache/nosvibe-calc`.
#[must_use]
pub fn cache_dir() -> PathBuf {
    std::env::var_os("NOSVIBE_CALC_CACHE").map_or_else(
        || {
            let home = std::env::var_os("HOME").unwrap_or_default();
            Path::new(&home).join(".cache").join("nosvibe-calc")
        },
        PathBuf::from,
    )
}

/// The cached answer's HTML, if any.
fn cached(dir: &Path, key: &str) -> Result<Option<String>, String> {
    let path = dir.join(format!("{key}.json"));
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    answer_html(&value["response"]).map(Some)
}

fn answer_html(response: &serde_json::Value) -> Result<String, String> {
    if response["status"] != "ok" {
        return Err(format!("the calculator refused: {}", response["message"]));
    }
    response["elements"]["damages"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "an answer without `damages`".to_owned())
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// Waits until the last request is at least [`PACE`] old, then notes this one and counts it.
fn pace(raw: &Path) -> Result<(), String> {
    let last_path = raw.join("last_request");
    let last: f64 = std::fs::read_to_string(&last_path)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0.0);
    let wait = PACE.as_secs_f64() - (now() - last);
    if wait > 0.0 {
        std::thread::sleep(Duration::from_secs_f64(wait));
    }
    std::fs::write(&last_path, now().to_string()).map_err(|e| e.to_string())?;
    let count_path = raw.join("count");
    let count: u64 = std::fs::read_to_string(&count_path)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0);
    std::fs::write(&count_path, (count + 1).to_string()).map_err(|e| e.to_string())
}

fn curl(args: &[&str], input: Option<&str>) -> Result<String, String> {
    let mut child = Command::new("curl")
        .args(["-sS", "-m", "30"])
        .args(args)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl: {e}"))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        std::io::Write::write_all(&mut stdin, text.as_bytes()).map_err(|e| e.to_string())?;
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("curl failed: {}", output.status));
    }
    String::from_utf8(output.stdout).map_err(|e| e.to_string())
}

/// The page's CSRF token, fetching the page (and its cookies) when asked or when none is kept.
fn token(raw: &Path, refresh: bool) -> Result<String, String> {
    let page = raw.join("dmg_pve.html");
    let cookies = raw.join("cookies.txt");
    if refresh || !page.exists() {
        pace(raw)?;
        let (page_arg, cookie_arg) = (page.display().to_string(), cookies.display().to_string());
        curl(&["-c", &cookie_arg, "-o", &page_arg, PAGE], None)?;
    }
    let text = std::fs::read_to_string(&page).map_err(|e| e.to_string())?;
    let marker = "csrf-token\" content=\"";
    let at = text.find(marker).ok_or("no CSRF token on the page")? + marker.len();
    Ok(text[at..].split('"').next().unwrap_or("").to_owned())
}

/// Sends one form; returns the answer as JSON.
fn send(raw: &Path, body: &str) -> Result<serde_json::Value, String> {
    let cookies = raw.join("cookies.txt").display().to_string();
    let url = format!("{PAGE}/calculate");
    for refresh in [false, true] {
        let header = format!("X-CSRF-TOKEN: {}", token(raw, refresh)?);
        pace(raw)?;
        let out = curl(
            &[
                "-b",
                &cookies,
                "-c",
                &cookies,
                "-H",
                &header,
                "-H",
                "X-Requested-With: XMLHttpRequest",
                "-H",
                "Accept: application/json",
                "--data-binary",
                "@-",
                "-w",
                "\n%{http_code}",
                &url,
            ],
            Some(body),
        )?;
        let (answer, code) = out.rsplit_once('\n').unwrap_or((&out, "0"));
        match code.trim() {
            "200" => return serde_json::from_str(answer).map_err(|e| e.to_string()),
            // An expired session: a fresh token once.
            "419" if !refresh => {}
            other => return Err(format!("HTTP {other}")),
        }
    }
    Err("the session could not be renewed".to_owned())
}

/// An observation's answer row: from the cache, or asked when `online`.
pub fn answer(observation: &Observation, online: bool) -> Result<(Observed, String), String> {
    let dir = cache_dir();
    let body = encode(&form(observation));
    let key = key(&body);
    let html = match cached(&dir, &key)? {
        Some(html) => html,
        None if online => {
            let raw = dir.join("raw");
            std::fs::create_dir_all(&raw).map_err(|e| e.to_string())?;
            let response = send(&raw, &body)?;
            let record = serde_json::json!({ "body": body, "response": response });
            std::fs::write(dir.join(format!("{key}.json")), record.to_string()).map_err(|e| e.to_string())?;
            answer_html(&response)?
        }
        None => return Err(format!("not asked yet (request {key})")),
    };
    rows(&html)
        .into_iter()
        .nth(observation.row)
        .ok_or_else(|| format!("the answer has no row {} (request {key})", observation.row))
}

/// Replaces the `observed` line that follows `name = "<name>"` in an evidence file's text.
#[must_use]
pub fn write_observed(text: &str, name: &str, observed: Observed) -> Option<String> {
    let name_line = format!("name = \"{name}\"");
    let at = text.find(&name_line)?;
    let from = at + text[at..].find("\nobserved = ")? + 1;
    let to = from + text[from..].find('\n').unwrap_or(text.len() - from);
    Some(format!(
        "{}observed = {{ min = {}, max = {} }}{}",
        &text[..from],
        observed.min,
        observed.max,
        &text[to..]
    ))
}

/// Runs the calculator observations of `files`; prints each answer and, with `write`, records it.
pub fn run(files: &[(PathBuf, EvidenceFile)], online: bool, write: bool) -> Result<(), String> {
    for (path, file) in files {
        if file.source != Source::Calculator {
            continue;
        }
        let mut text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        for observation in &file.observations {
            match answer(observation, online) {
                Ok((observed, label)) => {
                    let same = if observed == observation.observed {
                        "="
                    } else {
                        "CHANGED"
                    };
                    println!(
                        "{} {}: {} ~ {} [{label}] {same}",
                        path.display(),
                        observation.name,
                        observed.min,
                        observed.max
                    );
                    if write && let Some(updated) = write_observed(&text, &observation.name, observed) {
                        text = updated;
                    }
                }
                Err(error) => println!("{} {}: {error}", path.display(), observation.name),
            }
        }
        if write {
            std::fs::write(path, text).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
