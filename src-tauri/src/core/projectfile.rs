//! リポジトリの根に置く `repotether.toml` (と、コミットしない `repotether.local.toml`) を読む。
//! 本番・管理画面などの URL と、開発サーバーの起動のしかたを、リポジトリの側に書いておくためのファイル。
//!
//! ```toml
//! [[link]]
//! name = "本番"
//! url  = "https://example.com"
//!
//! [[dev]]
//! name    = "開発"
//! command = "pnpm dev"
//! cwd     = "."                       # 省略可。リポジトリの根からの相対
//! url     = "http://localhost:11420"
//! ```
//!
//! 読むだけで、書き換えない。知らないキーは無視する (あとで項目を足しても古い版で読めるように)。

use std::path::Path;

use serde::{Deserialize, Serialize};

/// 読むファイル。前にあるものから並べる (同じ URL は前のものを残す)
pub const FILES: &[&str] = &["repotether.toml", "repotether.local.toml"];

/// 大きすぎるファイルは読まない (手で書く設定なので、これで十分に足りる)
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFile {
    pub links: Vec<FileLink>,
    pub dev: Vec<DevEntry>,
    /// 読めなかったファイル・書き方の誤り。画面に出す
    pub problems: Vec<String>,
    /// 見つかったファイルの名前
    pub found: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileLink {
    pub name: String,
    pub url: String,
    /// どのファイルに書いてあったか
    pub file: String,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DevEntry {
    pub name: String,
    pub command: String,
    pub cwd: Option<String>,
    pub url: Option<String>,
    pub file: String,
}

#[derive(Deserialize, Default)]
struct Raw {
    #[serde(default)]
    link: Vec<RawLink>,
    #[serde(default)]
    dev: Vec<RawDev>,
}

#[derive(Deserialize)]
struct RawLink {
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
}

#[derive(Deserialize)]
struct RawDev {
    #[serde(default)]
    name: String,
    #[serde(default)]
    command: String,
    cwd: Option<String>,
    url: Option<String>,
}

/// フォルダの直下のファイルを読む。どれも無ければ中身の空のものを返す
pub fn read(dir: &Path) -> ProjectFile {
    let mut out = ProjectFile::default();
    for name in FILES {
        let path = dir.join(name);
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if !meta.is_file() {
            continue;
        }
        out.found.push(name.to_string());
        if meta.len() > MAX_BYTES {
            out.problems.push(format!("{name}: 大きすぎるので読みません ({} KB まで)", MAX_BYTES / 1024));
            continue;
        }
        match std::fs::read(&path) {
            Ok(bytes) => merge(&mut out, name, &String::from_utf8_lossy(&bytes)),
            Err(e) => out.problems.push(format!("{name}: {e}")),
        }
    }
    out
}

/// 1 つのファイルの中身を読んで足す
pub fn merge(out: &mut ProjectFile, file: &str, text: &str) {
    let raw: Raw = match toml::from_str(text) {
        Ok(r) => r,
        Err(e) => {
            // toml のエラーは複数行になるので、最初の行だけを出す
            let msg = e.to_string();
            out.problems.push(format!("{file}: 書き方の誤り: {}", msg.lines().next().unwrap_or("")));
            return;
        }
    };
    for (i, l) in raw.link.into_iter().enumerate() {
        let Some(url) = web_url(&l.url) else {
            out.problems.push(format!("{file}: [[link]] の {} 番目: http:// か https:// の URL ではありません: {}", i + 1, l.url));
            continue;
        };
        if out.links.iter().any(|x| x.url == url) {
            continue;
        }
        let name = non_empty(&l.name).unwrap_or_else(|| host_of(&url));
        out.links.push(FileLink { name, url, file: file.to_string() });
    }
    for (i, d) in raw.dev.into_iter().enumerate() {
        // 確かめの画面で見えるものと、動くものを食い違わせない
        if let Some(c) = [d.command.as_str(), d.cwd.as_deref().unwrap_or(""), d.url.as_deref().unwrap_or("")]
            .iter()
            .find_map(|s| s.chars().find(|c| is_hidden(*c)))
        {
            out.problems.push(format!("{file}: [[dev]] の {} 番目: 見えない文字 (U+{:04X}) が入っているので使いません", i + 1, c as u32));
            continue;
        }
        let command = d.command.trim().to_string();
        let url = match d.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(u) => match web_url(u) {
                Some(u) => Some(u),
                None => {
                    out.problems.push(format!("{file}: [[dev]] の {} 番目: http:// か https:// の URL ではありません: {u}", i + 1));
                    None
                }
            },
        };
        if command.is_empty() && url.is_none() {
            out.problems.push(format!("{file}: [[dev]] の {} 番目: command も url もありません", i + 1));
            continue;
        }
        let name = non_empty(&d.name).unwrap_or_else(|| "開発".to_string());
        let cwd = d.cwd.as_deref().and_then(non_empty);
        out.dev.push(DevEntry { name, command, cwd, url, file: file.to_string() });
    }
}

/// 画面では見えない (か、見え方を変える) 文字。制御文字・書字方向の制御・幅の無い文字など
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c as u32,
            0x00AD | 0x034F | 0x061C | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x180E | 0x3164 | 0xFEFF | 0xFFA0
            | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFFF0..=0xFFFB | 0xE0000..=0xE0FFF)
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// http / https の URL だけを通す (javascript: や file: は開かせない)
fn web_url(s: &str) -> Option<String> {
    let t = s.trim();
    let lower = t.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))?;
    if rest.is_empty() || rest.starts_with('/') || t.chars().any(char::is_whitespace) {
        return None;
    }
    Some(t.to_string())
}

fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.rsplit_once('@').map(|(_, h)| h).unwrap_or(host).to_string()
}

// ---- 開発サーバーの起動 ----

/// 起動を確かめたことを覚えるキー。フォルダ・作業フォルダ・コマンドのどれかが変われば、別のキーになる
pub fn approval_key(dir: &Path, cwd: Option<&str>, command: &str) -> String {
    format!("{}\t{}\t{}", dir.to_string_lossy().to_lowercase(), cwd.unwrap_or("."), command)
}

/// [[dev]] の cwd (リポジトリの根からの相対) を実際のフォルダにする。根の外へは出さない
pub fn resolve_cwd(dir: &Path, cwd: Option<&str>) -> Result<std::path::PathBuf, String> {
    let Some(c) = cwd.map(str::trim).filter(|c| !c.is_empty() && *c != ".") else {
        return Ok(dir.to_path_buf());
    };
    let rel = Path::new(c);
    if rel.is_absolute() || rel.components().any(|p| !matches!(p, std::path::Component::Normal(_) | std::path::Component::CurDir)) {
        return Err(format!("cwd はリポジトリの中の相対パスにしてください: {c}"));
    }
    let p = dir.join(rel);
    if !p.is_dir() {
        return Err(format!("cwd のフォルダがありません: {c}"));
    }
    Ok(p)
}

/// URL が手元 (localhost など) なら、そのポート。手元でなければ None
pub fn local_port(url: &str) -> Option<u16> {
    let rest = url.split_once("://")?.1;
    let hostport = rest.split(['/', '?', '#']).next()?;
    let (host, port) = if let Some(v6) = hostport.strip_prefix('[') {
        let (h, p) = v6.split_once(']')?;
        (h, p.strip_prefix(':'))
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (hostport, None),
        }
    };
    let host = host.to_ascii_lowercase();
    if !(host == "localhost" || host == "127.0.0.1" || host == "::1" || host.ends_with(".localhost")) {
        return None;
    }
    match port {
        Some(p) => p.parse().ok(),
        None if url.to_ascii_lowercase().starts_with("https") => Some(443),
        None => Some(80),
    }
}

/// 手元のポートで何かが待ち受けているか (IPv4 と IPv6 の両方を見る。Node の開発サーバーは ::1 だけのことがある)
pub fn port_open(port: u16) -> bool {
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;
    ["127.0.0.1", "[::1]"].iter().any(|h| {
        format!("{h}:{port}")
            .parse::<SocketAddr>()
            .is_ok_and(|a| TcpStream::connect_timeout(&a, Duration::from_millis(300)).is_ok())
    })
}

// ---- 雛形 ----

/// 雛形に入れる 1 つ (見つけた理由を添える)
struct Found {
    why: String,
    body: String,
}

fn q(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

fn link_block(why: &str, name: &str, url: &str) -> Found {
    Found { why: why.to_string(), body: format!("[[link]]\nname = {}\nurl  = {}\n", q(name), q(url)) }
}

fn dev_block(why: &str, name: &str, command: &str, url: Option<&str>) -> Found {
    let url = match url {
        Some(u) => format!("url     = {}\n", q(u)),
        None => "# url     = \"http://localhost:<ポート>\"   # ポートが分からなかった\n".to_string(),
    };
    Found { why: why.to_string(), body: format!("[[dev]]\nname    = {}\ncommand = {}\n{url}", q(name), q(command)) }
}

fn read_text(dir: &Path, name: &str) -> Option<String> {
    let p = dir.join(name);
    let meta = std::fs::metadata(&p).ok()?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return None;
    }
    std::fs::read(&p).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

fn first_num(re: &str, text: &str) -> Option<u16> {
    regex::Regex::new(re).ok()?.captures(text)?.get(1)?.as_str().parse().ok().filter(|p| *p > 0)
}

/// package.json の dev スクリプトから開発サーバーを探す
fn from_package_json(dir: &Path, out: &mut Vec<Found>) {
    let Some(text) = read_text(dir, "package.json") else { return };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { return };
    let scripts = json.get("scripts").and_then(|s| s.as_object());
    let Some((key, script)) = ["dev", "start", "serve"]
        .iter()
        .find_map(|k| scripts?.get(*k)?.as_str().map(|s| (*k, s.to_string())))
    else {
        return;
    };
    let pm = if dir.join("pnpm-lock.yaml").is_file() {
        "pnpm"
    } else if dir.join("yarn.lock").is_file() {
        "yarn"
    } else if dir.join("bun.lockb").is_file() || dir.join("bun.lock").is_file() {
        "bun run"
    } else {
        "npm run"
    };
    let command = if pm == "npm run" && key == "start" { "npm start".to_string() } else { format!("{pm} {key}") };

    // ポート: スクリプトの --port → vite.config の port → 道具の既定
    let mut why = format!("package.json の scripts.{key}");
    let port = first_num(r"--port[= ](\d{2,5})", &script)
        .or_else(|| first_num(r"(?:^|\s)-p[= ]?(\d{2,5})", &script))
        .or_else(|| {
            ["vite.config.ts", "vite.config.js", "vite.config.mts", "vite.config.mjs"].iter().find_map(|f| {
                let p = first_num(r"\bport\s*:\s*(\d{2,5})", &read_text(dir, f)?)?;
                why = format!("package.json の scripts.{key} と {f} の port");
                Some(p)
            })
        })
        .or_else(|| {
            if !script.contains("wrangler") {
                return None;
            }
            let (f, p) = wrangler_port(dir)?;
            why = format!("package.json の scripts.{key} と {f} の dev.port");
            Some(p)
        })
        .or_else(|| {
            let (tool, port) = [("vite", 5173), ("next", 3000), ("astro", 4321), ("nuxt", 3000), ("wrangler", 8787)]
                .into_iter()
                .find(|(t, _)| regex::Regex::new(&format!(r"\b{t}\b")).is_ok_and(|r| r.is_match(&script)))?;
            why = format!("package.json の scripts.{key} ({tool} の既定のポート)");
            Some(port)
        });
    let url = port.map(|p| format!("http://localhost:{p}"));
    out.push(dev_block(&why, "開発", &command, url.as_deref()));
}

const WRANGLER_FILES: &[&str] = &["wrangler.toml", "wrangler.jsonc", "wrangler.json"];

/// wrangler の設定の dev.port (toml の [dev] port と、json の "dev": { "port": n })
fn wrangler_port(dir: &Path) -> Option<(&'static str, u16)> {
    WRANGLER_FILES.iter().find_map(|f| {
        let text = read_text(dir, f)?;
        let p = first_num(r"(?s)\[dev\][^\[]*?\bport\s*=\s*(\d{2,5})", &text)
            .or_else(|| first_num(r#""dev"\s*:\s*\{[^}]*"port"\s*:\s*(\d{2,5})"#, &text))?;
        Some((*f, p))
    })
}

/// firebase.json と .firebaserc から、Hosting の URL・コンソール・Emulator を探す
fn from_firebase(dir: &Path, out: &mut Vec<Found>) {
    let Some(text) = read_text(dir, "firebase.json") else { return };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { return };
    let rc = read_text(dir, ".firebaserc")
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.pointer("/projects/default")?.as_str().map(str::to_string));
    // .firebaserc が無くても、Flutter の設定 (flutterfire configure が書く) に projectId がある
    let project = rc.clone().map(|p| (p, ".firebaserc の projects.default")).or_else(|| {
        let re = regex::Regex::new(r#""projectId"\s*:\s*"([a-z0-9-]+)""#).ok()?;
        Some((re.captures(&text)?[1].to_string(), "firebase.json の projectId"))
    });
    if let (Some(p), true) = (&rc, json.get("hosting").is_some()) {
        out.push(link_block("firebase.json の hosting と .firebaserc の projects.default", "本番", &format!("https://{p}.web.app")));
    }
    if let Some((p, why)) = project {
        out.push(link_block(why, "管理", &format!("https://console.firebase.google.com/project/{p}/overview")));
    }
    if let Some(port) = json.pointer("/emulators/ui/port").and_then(|p| p.as_u64()) {
        out.push(dev_block("firebase.json の emulators.ui.port", "Emu", "firebase emulators:start", Some(&format!("http://localhost:{port}"))));
    }
}

/// wrangler.toml / wrangler.json(c) から、独自ドメインの URL と wrangler dev を探す
fn from_wrangler(dir: &Path, has_dev: bool, out: &mut Vec<Found>) {
    let Some((file, text)) = WRANGLER_FILES.iter().find_map(|f| Some((*f, read_text(dir, f)?)))
    else {
        return;
    };
    let re = regex::Regex::new(r#"["']?(?:pattern|route)["']?\s*[=:]\s*["']([A-Za-z0-9.-]+\.[A-Za-z]{2,})[/*"']"#).unwrap();
    let mut seen = vec![];
    for c in re.captures_iter(&text) {
        let host = c[1].to_string();
        if !seen.contains(&host) {
            out.push(link_block(&format!("{file} の routes"), if seen.is_empty() { "本番" } else { &host }, &format!("https://{host}")));
            seen.push(host);
        }
    }
    if !has_dev {
        let port = wrangler_port(dir).map(|(_, p)| p).unwrap_or(8787);
        out.push(dev_block(&format!("{file} (wrangler dev)"), "開発", "npx wrangler dev", Some(&format!("http://localhost:{port}"))));
    }
}

/// フォルダの中の設定ファイルから、repotether.toml の雛形を作る。
/// app_links はアプリの設定で登録してある関連ページ (名前, URL)。ファイルへ移せるように写す
pub fn suggest(dir: &Path, app_links: &[(String, String)]) -> String {
    let mut found = vec![];
    from_package_json(dir, &mut found);
    let has_dev = !found.is_empty();
    from_firebase(dir, &mut found);
    from_wrangler(dir, has_dev, &mut found);
    for (name, url) in app_links {
        if web_url(url).is_some() && !found.iter().any(|f| f.body.contains(&q(url))) {
            found.push(link_block("アプリで登録してある関連ページ", name, url));
        }
    }

    let mut s = String::from(
        "# RepoTether が読む関連ページと開発サーバー。\n\
         # 見つけた設定から作った候補なので、違っていたら直す。名前は単語 1 つ (本番・管理・開発など)。\n",
    );
    if found.is_empty() {
        s.push_str(
            "# 候補が見つからなかったので、書き方の例だけを置く。\n\n\
             # [[link]]\n# name = \"本番\"\n# url  = \"https://example.com\"\n\n\
             # [[dev]]\n# name    = \"開発\"\n# command = \"pnpm dev\"\n# url     = \"http://localhost:5173\"\n",
        );
        return s;
    }
    // 理由が前と同じなら (アプリで登録したものが続くときなど)、注記は繰り返さない
    let mut last = String::new();
    for f in found {
        if f.why == last {
            s.push_str(&format!("\n{}", f.body));
        } else {
            s.push_str(&format!("\n# {}\n{}", f.why, f.body));
            last = f.why;
        }
    }
    s
}

/// 雛形を書き出す。すでにあれば書かない。
/// local なら repotether.local.toml に書き、exclude なら .git/info/exclude に足す (コミットに混ざらないように)。
/// 書いたファイルのパスと、知らせることを返す
pub fn create(dir: &Path, local: bool, content: &str, exclude: bool) -> Result<(String, Vec<String>), String> {
    toml::from_str::<toml::Table>(content).map_err(|e| format!("書き方の誤り: {}", e.to_string().lines().next().unwrap_or("")))?;
    let name = if local { FILES[1] } else { FILES[0] };
    let path = dir.join(name);
    let mut notes = vec![];
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { format!("{name} はもうあります") } else { format!("{name}: {e}") })?;
        f.write_all(content.as_bytes()).map_err(|e| format!("{name}: {e}"))?;
    }
    if local && exclude {
        let git = dir.join(".git");
        if git.is_dir() {
            let info = git.join("info");
            let ex = info.join("exclude");
            let cur = std::fs::read_to_string(&ex).unwrap_or_default();
            if !cur.lines().any(|l| l.trim() == name || l.trim() == format!("/{name}")) {
                std::fs::create_dir_all(&info).map_err(|e| e.to_string())?;
                let sep = if cur.is_empty() || cur.ends_with('\n') { "" } else { "\n" };
                std::fs::write(&ex, format!("{cur}{sep}/{name}\n")).map_err(|e| e.to_string())?;
                notes.push(format!(".git/info/exclude に /{name} を足しました"));
            }
        } else {
            notes.push(format!(".git がフォルダではない (worktree やサブモジュール) ので、{name} を .gitignore に入れてください"));
        }
    }
    Ok((path.to_string_lossy().into_owned(), notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("repotether-pf-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn cwd_stays_inside_the_repo() {
        let d = temp("cwd");
        std::fs::create_dir_all(d.join("apps").join("web")).unwrap();
        assert_eq!(resolve_cwd(&d, None).unwrap(), d);
        assert_eq!(resolve_cwd(&d, Some(".")).unwrap(), d);
        assert_eq!(resolve_cwd(&d, Some("apps/web")).unwrap(), d.join("apps/web"));
        assert!(resolve_cwd(&d, Some("..")).is_err());
        assert!(resolve_cwd(&d, Some("apps/../../x")).is_err());
        assert!(resolve_cwd(&d, Some("C:\\Windows")).is_err());
        assert!(resolve_cwd(&d, Some("nothing")).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn local_port_only_for_this_pc() {
        assert_eq!(local_port("http://localhost:11420"), Some(11420));
        assert_eq!(local_port("http://127.0.0.1:5173/app"), Some(5173));
        assert_eq!(local_port("http://[::1]:3000/"), Some(3000));
        assert_eq!(local_port("http://LOCALHOST"), Some(80));
        assert_eq!(local_port("https://example.com:8443"), None);
        assert_eq!(local_port("http://localhost.example.com:80"), None);
    }

    #[test]
    fn port_open_sees_a_listener() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(port_open(port));
        drop(l);
        assert!(!port_open(port));
    }

    #[test]
    fn approval_key_changes_with_command() {
        let d = Path::new("C:\\Repos\\A");
        assert_ne!(approval_key(d, None, "pnpm dev"), approval_key(d, None, "pnpm dev; calc"));
        assert_ne!(approval_key(d, None, "pnpm dev"), approval_key(d, Some("web"), "pnpm dev"));
        assert_eq!(approval_key(d, None, "pnpm dev"), approval_key(Path::new("c:\\repos\\a"), None, "pnpm dev"));
    }

    #[test]
    fn suggest_finds_vite_firebase_and_app_links() {
        let d = temp("suggest");
        std::fs::write(d.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
        std::fs::write(d.join("pnpm-lock.yaml"), "").unwrap();
        std::fs::write(d.join("vite.config.js"), "export default { server: { port: 11420, strictPort: true } }").unwrap();
        std::fs::write(d.join("firebase.json"), r#"{"hosting":{},"emulators":{"ui":{"port":14000}}}"#).unwrap();
        std::fs::write(d.join(".firebaserc"), r#"{"projects":{"default":"my-app"}}"#).unwrap();
        let s = suggest(&d, &[("Resend".into(), "https://resend.com/home".into()), ("同じ".into(), "https://my-app.web.app".into())]);
        let mut f = ProjectFile::default();
        merge(&mut f, "x", &s);
        assert!(f.problems.is_empty(), "{:?}\n{s}", f.problems);
        let dev: Vec<_> = f.dev.iter().map(|d| (d.name.as_str(), d.command.as_str(), d.url.as_deref())).collect();
        assert_eq!(dev, vec![("開発", "pnpm dev", Some("http://localhost:11420")), ("Emu", "firebase emulators:start", Some("http://localhost:14000"))]);
        let links: Vec<_> = f.links.iter().map(|l| (l.name.as_str(), l.url.as_str())).collect();
        assert_eq!(
            links,
            vec![
                ("本番", "https://my-app.web.app"),
                ("管理", "https://console.firebase.google.com/project/my-app/overview"),
                ("Resend", "https://resend.com/home"),
            ]
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn suggest_wrangler_script_reads_jsonc_port_and_flutter_project() {
        // osvscan の形: scripts.dev が wrangler dev で、ポートは wrangler.jsonc の dev.port
        let d = temp("wjsonc");
        std::fs::write(d.join("package.json"), r#"{"scripts":{"dev":"wrangler dev"}}"#).unwrap();
        std::fs::write(d.join("wrangler.jsonc"), "{\n  // コメント\n  \"dev\": { \"port\": 20001 },\n  \"workers_dev\": true\n}").unwrap();
        let mut f = ProjectFile::default();
        merge(&mut f, "x", &suggest(&d, &[]));
        assert_eq!(f.dev.len(), 1, "wrangler dev を二重に出さない");
        assert_eq!(f.dev[0].url.as_deref(), Some("http://localhost:20001"));
        std::fs::remove_dir_all(&d).unwrap();

        // farmsim の形: Flutter の firebase.json に projectId だけがある
        let d = temp("flutter");
        std::fs::write(d.join("firebase.json"), r#"{"flutter":{"platforms":{"dart":{"lib/firebase_options.dart":{"projectId":"firmsim"}}}}}"#).unwrap();
        let mut f = ProjectFile::default();
        merge(&mut f, "x", &suggest(&d, &[]));
        assert_eq!(f.links.len(), 1);
        assert_eq!(f.links[0].url, "https://console.firebase.google.com/project/firmsim/overview");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn suggest_wrangler_routes_and_empty() {
        let d = temp("wrangler");
        assert!(suggest(&d, &[]).contains("候補が見つからなかった"));
        std::fs::write(d.join("wrangler.toml"), "name = \"x\"\nroutes = [{ pattern = \"app.example.com/*\", zone_name = \"example.com\" }]\n[dev]\nport = 18787\n").unwrap();
        let mut f = ProjectFile::default();
        merge(&mut f, "x", &suggest(&d, &[]));
        assert_eq!(f.links[0].url, "https://app.example.com");
        assert_eq!(f.dev[0].url.as_deref(), Some("http://localhost:18787"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn suggest_unknown_port_is_left_as_comment() {
        let d = temp("noport");
        std::fs::write(d.join("package.json"), r#"{"scripts":{"dev":"node server.js"}}"#).unwrap();
        let s = suggest(&d, &[]);
        let mut f = ProjectFile::default();
        merge(&mut f, "x", &s);
        assert_eq!(f.dev[0].command, "npm run dev");
        assert_eq!(f.dev[0].url, None);
        assert!(s.contains("ポートが分からなかった"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn create_does_not_overwrite_and_adds_exclude_once() {
        let d = temp("create");
        std::fs::create_dir_all(d.join(".git")).unwrap();
        let (p, notes) = create(&d, true, "[[link]]\nurl = \"https://example.com\"\n", true).unwrap();
        assert!(p.ends_with("repotether.local.toml"));
        assert_eq!(notes.len(), 1);
        assert_eq!(std::fs::read_to_string(d.join(".git/info/exclude")).unwrap(), "/repotether.local.toml\n");
        assert!(create(&d, true, "", true).unwrap_err().contains("もうあります"));
        std::fs::remove_file(d.join("repotether.local.toml")).unwrap();
        let (_, notes) = create(&d, true, "", true).unwrap();
        assert!(notes.is_empty(), "exclude には二度足さない");
        assert!(create(&d, false, "[[link]", false).unwrap_err().starts_with("書き方の誤り"));
        assert!(!d.join("repotether.toml").exists(), "誤りがあれば書かない");
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn parse(text: &str) -> ProjectFile {
        let mut out = ProjectFile::default();
        merge(&mut out, "repotether.toml", text);
        out
    }

    #[test]
    fn reads_links_and_dev() {
        let f = parse(
            r#"
            [[link]]
            name = "本番"
            url = "https://example.com"

            [[link]]
            url = "https://dash.cloudflare.com/abc"

            [[dev]]
            command = "pnpm dev"
            url = "http://localhost:11420"
            unknown = "無視する"
            "#,
        );
        assert!(f.problems.is_empty(), "{:?}", f.problems);
        assert_eq!(f.links.len(), 2);
        assert_eq!(f.links[0].name, "本番");
        assert_eq!(f.links[1].name, "dash.cloudflare.com", "名前が無ければホスト名");
        assert_eq!(f.dev.len(), 1);
        assert_eq!(f.dev[0].name, "開発", "名前が無ければ「開発」");
        assert_eq!(f.dev[0].url.as_deref(), Some("http://localhost:11420"));
        assert_eq!(f.dev[0].cwd, None);
    }

    #[test]
    fn rejects_non_web_urls() {
        let f = parse(
            r#"
            [[link]]
            url = "javascript:alert(1)"
            [[link]]
            url = "file:///C:/x"
            [[link]]
            url = "https://"
            [[dev]]
            name = "x"
            url = "ftp://example.com"
            "#,
        );
        assert!(f.links.is_empty());
        assert!(f.dev.is_empty(), "command も正しい url も無いものは捨てる");
        assert_eq!(f.problems.len(), 5, "{:?}", f.problems);
    }

    #[test]
    fn dev_with_hidden_characters_is_not_used() {
        // 右から左への上書き (U+202E)・幅の無い空白・タブ・ESC
        for cmd in ["pnpm dev \u{202E}clac", "pnpm\u{200B} dev", "pnpm dev\t& calc", "pnpm dev \u{1b}[8m& calc"] {
            let f = parse(&format!("[[dev]]\ncommand = {}\nurl = \"http://localhost:5173\"", toml::Value::String(cmd.into())));
            assert!(f.dev.is_empty(), "{cmd:?}");
            assert!(f.problems[0].contains("見えない文字"), "{:?}", f.problems);
        }
        let f = parse("[[dev]]\ncommand = \"pnpm dev\"\ncwd = \"web\u{2066}\"");
        assert!(f.dev.is_empty());
        let f = parse("[[dev]]\ncommand = \"pnpm dev -- --host 開発.local\"");
        assert_eq!(f.dev.len(), 1, "日本語はそのまま使える");
    }

    #[test]
    fn broken_toml_is_a_problem_not_a_panic() {
        let f = parse("[[link]\nname = ");
        assert!(f.links.is_empty());
        assert_eq!(f.problems.len(), 1);
        assert!(f.problems[0].starts_with("repotether.toml: 書き方の誤り"));
    }

    #[test]
    fn earlier_file_wins_on_same_url() {
        let mut out = ProjectFile::default();
        merge(&mut out, "repotether.toml", "[[link]]\nname = \"本番\"\nurl = \"https://example.com\"");
        merge(&mut out, "repotether.local.toml", "[[link]]\nname = \"別名\"\nurl = \"https://example.com\"\n[[link]]\nurl = \"https://admin.example.com\"");
        assert_eq!(out.links.len(), 2);
        assert_eq!(out.links[0].name, "本番");
        assert_eq!(out.links[1].file, "repotether.local.toml");
    }

    #[test]
    fn reads_from_folder() {
        let dir = std::env::temp_dir().join(format!("repotether-projectfile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read(&dir), ProjectFile::default(), "無ければ空");
        std::fs::write(dir.join("repotether.local.toml"), "[[link]]\nurl = \"https://example.com\"").unwrap();
        let f = read(&dir);
        assert_eq!(f.found, vec!["repotether.local.toml"]);
        assert_eq!(f.links.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
