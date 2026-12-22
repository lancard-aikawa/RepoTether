//! 1 つのリポジトリから状態とコミットを読む。git CLI を呼ぶ (libgit2 は使わない)。

use std::path::Path;

use super::discover;
use super::model::{BranchInfo, Commit, LocalRepo, Remote};
use super::util::{self, git};

/// 状態のファイル更新時刻を調べる上限 (未追跡が大量にあるリポジトリ対策)
const MAX_STAT_FILES: usize = 300;

/// .git (worktree ならその worktree 用のフォルダ) の中で、git の操作で更新時刻が変わるファイル
const STAMP_FILES: &[&str] = &["HEAD", "index", "FETCH_HEAD", "ORIG_HEAD", "MERGE_HEAD", "logs/HEAD"];

/// 共通のフォルダ (worktree でなければ .git と同じ) の中で見るファイル。refs/ の下は別にたどる
const STAMP_COMMON_FILES: &[&str] = &["packed-refs", "FETCH_HEAD", "reftable/tables.list"];

/// refs/ の下をたどる深さの上限 (refs/remotes/origin/feature/x のような階層のあるブランチ名のため)
const STAMP_REF_DEPTH: usize = 8;

fn mtime_ns(p: &Path) -> String {
    util::mtime(p)
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().to_string())
        .unwrap_or_default()
}

/// refs/ とその下のフォルダの更新時刻。ブランチの作成・更新・削除・push・stash は、
/// ロックファイルを作って置き換えるので、そのファイルがあるフォルダの時刻が変わる
fn ref_dir_mtimes(dir: &Path, depth: usize, out: &mut Vec<String>) {
    out.push(mtime_ns(dir));
    if depth >= STAMP_REF_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut subs: Vec<std::path::PathBuf> =
        entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    subs.sort();
    for d in subs {
        ref_dir_mtimes(&d, depth + 1, out);
    }
}

/// .git の中の、git の操作 (コミット・切り替え・add・pull・fetch・push・stash・ブランチの作成や削除) で
/// 変わるファイルとフォルダの更新時刻をつないだもの。git を起動しないので軽い。
/// 前回と同じなら、その間に git の操作は無かったとみなせる (作業ツリーのファイルだけの変更は拾えない)
pub fn stamp(path: &Path) -> Option<String> {
    let dir = discover::git_dir(path)?;
    let common = discover::common_dir(&dir);
    let mut parts: Vec<String> = STAMP_FILES.iter().map(|f| mtime_ns(&dir.join(f))).collect();
    parts.extend(STAMP_COMMON_FILES.iter().map(|f| mtime_ns(&common.join(f))));
    ref_dir_mtimes(&common.join("refs"), 0, &mut parts);
    Some(parts.join(","))
}

pub fn inspect(path: &Path, history_days: u32) -> (LocalRepo, Vec<Commit>) {
    let display = util::display_path(&path.to_string_lossy());
    let mut repo = LocalRepo {
        id: util::path_key(&display),
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| display.clone()),
        path: display,
        // 読む前に取る。読んでいる間に変わっても、次の回で違いに気付けるように
        git_stamp: stamp(path),
        inspected_at: Some(chrono::Local::now().to_rfc3339()),
        // ファイルを見るだけなので、git が読めないリポジトリでも調べる
        languages: Some(super::lang::detect(path)),
        ..Default::default()
    };

    if let Err(e) = read_status(path, &mut repo) {
        repo.error = Some(e);
        return (repo, vec![]);
    }
    repo.remotes = read_remotes(path);
    read_branches(path, &mut repo);
    repo.last_fetch_at = discover::git_dir(path)
        .and_then(|d| util::mtime(&d.join("FETCH_HEAD")))
        .map(util::system_time_to_rfc3339);

    let commits = read_log(path, &repo.id, history_days).unwrap_or_default();
    (repo, commits)
}

/// `git status --porcelain=v2 --branch --show-stash`
fn read_status(path: &Path, repo: &mut LocalRepo) -> Result<(), String> {
    let out = git(
        path,
        &["status", "--porcelain=v2", "--branch", "--show-stash", "--untracked-files=normal"],
    )?;
    let mut changed: Vec<String> = vec![];
    for line in out.lines() {
        if let Some(h) = line.strip_prefix("# ") {
            let (k, v) = h.split_once(' ').unwrap_or((h, ""));
            match k {
                "branch.oid" if v != "(initial)" => repo.head = Some(v.to_string()),
                "branch.head" if v != "(detached)" => repo.branch = Some(v.to_string()),
                "branch.upstream" => repo.upstream = Some(v.to_string()),
                "branch.ab" => {
                    for part in v.split_whitespace() {
                        if let Some(n) = part.strip_prefix('+') {
                            repo.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = part.strip_prefix('-') {
                            repo.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                "stash" => repo.stashes = v.parse().unwrap_or(0),
                _ => {}
            }
            continue;
        }
        let mut it = line.splitn(2, ' ');
        let kind = it.next().unwrap_or("");
        let rest = it.next().unwrap_or("");
        match kind {
            "1" | "2" => {
                let xy: Vec<char> = rest.chars().take(2).collect();
                if xy.first().is_some_and(|c| *c != '.') {
                    repo.staged += 1;
                }
                if xy.get(1).is_some_and(|c| *c != '.') {
                    repo.modified += 1;
                }
                // 1: XY sub mH mI mW hH hI path / 2: ... Xscore path<TAB>orig
                let fields = if kind == "1" { 8 } else { 9 };
                if let Some(p) = rest.splitn(fields, ' ').nth(fields - 1) {
                    changed.push(p.split('\t').next().unwrap_or(p).to_string());
                }
            }
            "u" => {
                repo.conflicted += 1;
                if let Some(p) = rest.splitn(10, ' ').nth(9) {
                    changed.push(p.to_string());
                }
            }
            "?" => {
                repo.untracked += 1;
                changed.push(rest.to_string());
            }
            _ => {}
        }
    }
    let newest = changed
        .iter()
        .take(MAX_STAT_FILES)
        .filter_map(|p| util::mtime(&path.join(p.trim_end_matches('/'))))
        .max();
    repo.dirty_modified_at = newest.map(util::system_time_to_rfc3339);
    Ok(())
}

fn read_remotes(path: &Path) -> Vec<Remote> {
    let Ok(out) = git(path, &["remote", "-v"]) else {
        return vec![];
    };
    let mut remotes: Vec<Remote> = vec![];
    for line in out.lines() {
        // origin\thttps://... (fetch)
        let Some((name, rest)) = line.split_once('\t') else { continue };
        if !rest.ends_with("(fetch)") {
            continue;
        }
        let url = rest.trim_end_matches("(fetch)").trim().to_string();
        remotes.push(Remote {
            name: name.to_string(),
            key: util::remote_key(&url),
            url,
        });
    }
    remotes
}

fn read_branches(path: &Path, repo: &mut LocalRepo) {
    let fmt = "%(refname)%09%(upstream:short)%09%(upstream:track)%09%(committerdate:iso-strict)%09%(symref)";
    let Ok(out) = git(path, &["for-each-ref", &format!("--format={fmt}"), "refs/heads", "refs/remotes"])
    else {
        return;
    };

    let mut locals: Vec<BranchInfo> = vec![];
    let mut origin_head: Option<String> = None;
    let mut remote_names: Vec<String> = vec![];
    for line in out.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 5 {
            continue;
        }
        let (refname, upstream, track, date, symref) = (f[0], f[1], f[2], f[3], f[4]);
        if let Some(name) = refname.strip_prefix("refs/heads/") {
            let (ahead, behind, gone) = parse_track(track);
            locals.push(BranchInfo {
                name: name.to_string(),
                upstream: (!upstream.is_empty()).then(|| upstream.to_string()),
                ahead,
                behind,
                gone,
                merged: false,
                last_commit_at: (!date.is_empty()).then(|| date.to_string()),
            });
        } else if let Some(name) = refname.strip_prefix("refs/remotes/") {
            if name.ends_with("/HEAD") {
                if name.starts_with("origin/") {
                    // refs/remotes/origin/main -> main
                    origin_head = symref
                        .strip_prefix("refs/remotes/origin/")
                        .map(|s| s.to_string());
                }
            } else {
                remote_names.push(name.to_string());
            }
        }
    }

    repo.last_commit_at = locals
        .iter()
        .filter_map(|b| b.last_commit_at.as_deref())
        .max_by(|a, b| compare_rfc3339(a, b))
        .map(|s| s.to_string());

    let has_local = |n: &str| locals.iter().any(|b| b.name == n);
    let default = origin_head
        .filter(|d| has_local(d) || remote_names.iter().any(|r| r == &format!("origin/{d}")))
        .or_else(|| ["main", "master", "develop"].iter().find(|n| has_local(n)).map(|s| s.to_string()))
        .or_else(|| repo.branch.clone());
    repo.default_branch = default.clone();

    // 既定ブランチに取り込み済みのブランチ。ローカルに既定ブランチが無ければ origin 側と比べる
    if let Some(d) = &default {
        let base = if has_local(d) { d.clone() } else { format!("origin/{d}") };
        if let Ok(merged) = git(
            path,
            &["for-each-ref", &format!("--merged={base}"), "--format=%(refname:short)", "refs/heads"],
        ) {
            let merged: Vec<&str> = merged.lines().collect();
            for b in &mut locals {
                b.merged = merged.contains(&b.name.as_str());
            }
        }
    }

    // 注意が要るものだけ残す: 既定ブランチ以外で、未マージ・未 push・upstream なし・upstream 消失
    repo.branches = locals
        .into_iter()
        .filter(|b| Some(&b.name) != default.as_ref())
        .filter(|b| !b.merged || b.ahead > 0 || b.gone)
        .collect();
}

/// "[ahead 1, behind 2]" / "[gone]" / ""
fn parse_track(track: &str) -> (u32, u32, bool) {
    let t = track.trim_matches(|c| c == '[' || c == ']');
    let mut ahead = 0;
    let mut behind = 0;
    let mut gone = false;
    for part in t.split(',') {
        let part = part.trim();
        if part == "gone" {
            gone = true;
        } else if let Some(n) = part.strip_prefix("ahead ") {
            ahead = n.parse().unwrap_or(0);
        } else if let Some(n) = part.strip_prefix("behind ") {
            behind = n.parse().unwrap_or(0);
        }
    }
    (ahead, behind, gone)
}

fn compare_rfc3339(a: &str, b: &str) -> std::cmp::Ordering {
    let pa = chrono::DateTime::parse_from_rfc3339(a).ok();
    let pb = chrono::DateTime::parse_from_rfc3339(b).ok();
    pa.cmp(&pb)
}

/// ブランチ・リモート追跡・タグから届くコミット。stash は含めない。
fn read_log(path: &Path, repo_id: &str, history_days: u32) -> Result<Vec<Commit>, String> {
    let since = format!("--since={history_days}.days");
    let out = git(
        path,
        &[
            "log",
            "--branches",
            "--remotes",
            "--tags",
            &since,
            LOG_FORMAT,
        ],
    )?;
    Ok(parse_log(&out, repo_id))
}

const LOG_FORMAT: &str = "--format=%H%x1f%aI%x1f%an%x1f%ae%x1f%P%x1f%s%x1e";

/// 期間に関係なく、新しい方から skip 件を飛ばして limit 件読む (詳細パネルの「次の 10 件」)。
/// authors があれば、その作者 (メールアドレス、完全一致ではなく部分一致) のコミットだけ。
/// 取り込み (read_log) と同じ並び (コミット日時の新しい順) なので、skip = 表示済みの件数で続きが読める
pub fn log_page(path: &Path, repo_id: &str, skip: u32, limit: u32, authors: &[String]) -> Result<Vec<Commit>, String> {
    let skip = format!("--skip={skip}");
    let limit = format!("-n{}", limit.min(200));
    let mut args: Vec<String> = ["log", "--branches", "--remotes", "--tags"].iter().map(|s| s.to_string()).collect();
    args.push(skip);
    args.push(limit);
    if !authors.is_empty() {
        // メールアドレスの . や + を正規表現として扱わない
        args.push("--fixed-strings".into());
        for a in authors {
            args.push(format!("--author=<{}>", a.trim()));
        }
    }
    args.push(LOG_FORMAT.into());
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let out = git(path, &refs)?;
    Ok(parse_log(&out, repo_id))
}

fn parse_log(out: &str, repo_id: &str) -> Vec<Commit> {
    let mut commits = vec![];
    for rec in out.split('\x1e') {
        let rec = rec.trim_matches(['\n', '\r']);
        let f: Vec<&str> = rec.split('\x1f').collect();
        if f.len() < 6 {
            continue;
        }
        commits.push(Commit {
            repo_id: repo_id.to_string(),
            hash: f[0].to_string(),
            at: f[1].to_string(),
            author_name: f[2].to_string(),
            author_email: f[3].to_string(),
            is_merge: f[4].split_whitespace().count() > 1,
            subject: f[5].to_string(),
        });
    }
    commits
}

/// fetch 1 回の上限。接続できない古いサーバーを待ち続けない
const FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// そのコミットが手元にあるか。`rev-parse -q --verify` は、無ければ 1、リポジトリを読めなければ 128 で終わる。
/// 読めないとき (None) は「無い」と言わない (読めないリポジトリに印を付けないため)
pub fn has_commit(path: &Path, sha: &str) -> Option<bool> {
    if sha.is_empty() || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match util::git_code(path, &["rev-parse", "-q", "--verify", &format!("{sha}^{{commit}}")])? {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

/// `git fetch --all --prune`。裏で動くので、認証の画面やパスワードの入力は一切出さない
/// (出せないときは失敗にする)。FETCH_TIMEOUT を過ぎたら打ち切る。
pub fn fetch(path: &Path) -> Result<(), String> {
    let mut cmd = std::process::Command::new("git");
    cmd.arg("-C")
        .arg(path)
        .args(util::GIT_SAFE_CONFIG)
        .args(["-c", "credential.interactive=false", "fetch", "--all", "--prune", "--quiet"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ConnectTimeout=10")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    util::hide_window(&mut cmd);
    match run_with_timeout(cmd, FETCH_TIMEOUT)? {
        None => Ok(()),
        Some(err) => {
            let first = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("fetch に失敗しました");
            Err(util::truncate_chars(first.trim(), 200))
        }
    }
}

/// cmd を動かして終わるのを待つ。成功なら None、失敗なら標準エラーの中身。timeout を過ぎたら打ち切って Err。
/// 打ち切ると途中で止まるので、途中で止めてよいもの (fetch のような通信) にだけ使うこと。
/// 標準エラーは別スレッドで読み続ける (出力が多くても、子がパイプへの書き込みで止まらないように)
fn run_with_timeout(mut cmd: std::process::Command, timeout: std::time::Duration) -> Result<Option<String>, String> {
    let mut child = cmd.spawn().map_err(|e| format!("git を起動できません: {e}"))?;
    let reader = child.stderr.take().map(|mut e| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut bytes = Vec::new();
            let _ = e.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        })
    });
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let err = reader.and_then(|r| r.join().ok()).unwrap_or_default();
                return Ok(if status.success() { None } else { Some(err) });
            }
            Ok(None) if started.elapsed() > timeout => {
                // 読むスレッドは待たない (孫が生き残ってパイプを握っていると、いつまでも終わらない)
                kill_tree(&mut child);
                return Err(format!("{} 秒で応答がないので打ち切りました", timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// 子を、その子孫 (git-remote-https など) ごと止める
fn kill_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("taskkill");
        cmd.args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        util::hide_window(&mut cmd);
        let _ = cmd.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// pull の通信 (fetch) の上限。取り込み (作業ツリーの書き換え) は途中で止めない
const PULL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// pull の結果。before / after は前後の HEAD、commits は取り込んだコミットの数 (0 なら最新だった)
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PullResult {
    pub before: Option<String>,
    pub after: Option<String>,
    pub commits: u32,
}

/// `git pull --ff-only` と同じこと (追跡先を fetch して、早送りで取り込む) を 2 段でする。
/// 早送りだけなので、マージコミットを作らず、競合も起こさない。早送りできない (分岐している) とき、
/// 未コミットの変更と重なるときは、git が何も変えずに止める。
/// 2 段に分けるのは、打ち切ってよいのが通信だけだから: fetch は PULL_TIMEOUT で打ち切り、
/// 取り込み (作業ツリーを書き換え、post-merge フックも動く) は終わるまで待つ。
/// 画面のボタンから動かすので、認証は git の資格情報マネージャーに任せる (端末での入力はさせない)。
pub fn pull(path: &Path) -> Result<PullResult, String> {
    // 失敗の理由を文から見分けるので、英語のままにする
    let git_cmd = |args: &[&str]| {
        let mut cmd = std::process::Command::new("git");
        cmd.arg("-C")
            .arg(path)
            .args(util::GIT_SAFE_CONFIG)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        util::hide_window(&mut cmd);
        cmd
    };
    let head = || git(path, &["rev-parse", "--verify", "--quiet", "HEAD"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

    // 追跡先が無い・ブランチにいないなら、通信する前に止める
    let out = git_cmd(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"])
        .output()
        .map_err(|e| format!("git を起動できません: {e}"))?;
    if !out.status.success() {
        return Err(explain_pull_error(String::from_utf8_lossy(&out.stderr).trim()));
    }

    let before = head();
    // 引数なしの fetch は、今のブランチの追跡先のリモートから取る
    if let Some(err) = run_with_timeout(git_cmd(&["fetch", "--quiet"]), PULL_TIMEOUT)? {
        return Err(explain_pull_error(err.trim()));
    }
    let out = git_cmd(&["merge", "--ff-only", "--quiet", "@{upstream}"])
        .output()
        .map_err(|e| format!("git を起動できません: {e}"))?;
    if !out.status.success() {
        return Err(explain_pull_error(String::from_utf8_lossy(&out.stderr).trim()));
    }
    let after = head();
    let commits = match (&before, &after) {
        (Some(a), Some(b)) if a != b => git(path, &["rev-list", "--count", &format!("{a}..{b}")])
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0),
        _ => 0,
    };
    Ok(PullResult { before, after, commits })
}

/// pull が失敗した理由を、よくあるものは日本語で添える (git の文はそのまま後ろに付ける)
fn explain_pull_error(err: &str) -> String {
    let hint = if err.contains("would be overwritten") {
        "未コミットの変更 (か未追跡のファイル) と重なるので、取り込みませんでした。コミットするか stash してから、もう一度 pull してください。"
    } else if err.contains("Not possible to fast-forward") || err.contains("divergent") || err.contains("diverging") {
        "ローカルとリモートが分岐していて、早送りできません。端末で rebase か merge をしてください。"
    } else if err.contains("no tracking information") || err.contains("no upstream configured") {
        "追跡先のブランチが決まっていません。"
    } else if err.contains("not currently on a branch") || err.contains("HEAD does not point to a branch") {
        "ブランチにいません (detached HEAD)。"
    } else if err.contains("unmerged files") || err.contains("unfinished merge") || err.contains("MERGE_HEAD exists") {
        "マージの途中です。競合を解決してコミットするか、取り消してください。"
    } else {
        ""
    };
    let err = if err.is_empty() { "pull に失敗しました" } else { err };
    let body = util::truncate_chars(err, 800);
    if hint.is_empty() {
        body
    } else {
        format!("{hint}\n{body}")
    }
}

/// `git clone <url> <dest>`。認証は git の資格情報マネージャーに任せる。
pub fn clone(url: &str, dest: &Path) -> Result<(), String> {
    let ok_scheme = ["https://", "http://", "ssh://", "git://"].iter().any(|s| url.starts_with(s))
        || (url.contains('@') && util::remote_key(url).is_some() && !url.contains("://"));
    if url.starts_with('-') || !ok_scheme {
        return Err(format!("クローンできない URL です: {url}"));
    }
    if !dest.is_absolute() {
        return Err("クローン先は絶対パスで指定してください".into());
    }
    if dest.exists() {
        return Err(format!("{} は既にあります", dest.display()));
    }
    let parent = dest.parent().ok_or("クローン先が不正です")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new("git");
    cmd.arg("clone").arg("--").arg(url).arg(dest).env("GIT_TERMINAL_PROMPT", "0");
    util::hide_window(&mut cmd);
    let out = cmd.output().map_err(|e| format!("git を起動できません: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_parsing() {
        assert_eq!(parse_track("[ahead 2, behind 3]"), (2, 3, false));
        assert_eq!(parse_track("[gone]"), (0, 0, true));
        assert_eq!(parse_track(""), (0, 0, false));
    }
}

#[cfg(test)]
mod log_page_tests {
    use super::*;

    /// このリポジトリ自身で、続きが重ならずに読めるか
    #[test]
    fn pages_do_not_overlap() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let a = log_page(root, "x", 0, 3, &[]).unwrap();
        let b = log_page(root, "x", 3, 3, &[]).unwrap();
        assert_eq!(a.len(), 3);
        assert!(!b.is_empty());
        assert!(b.iter().all(|c| !a.iter().any(|d| d.hash == c.hash)));
        // 作者で絞る (このリポジトリのコミットは noreply ではない自分のアドレス)
        let none = log_page(root, "x", 0, 5, &["nobody@example.invalid".into()]).unwrap();
        assert!(none.is_empty());
    }
}

#[cfg(test)]
mod stamp_tests {
    use super::*;

    fn run(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "init.defaultBranch=main"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// 操作の前後で stamp が変わるか。更新時刻の粒度に負けないよう、操作の前に少し待つ
    fn changes(repo: &Path, op: impl FnOnce()) -> bool {
        let before = stamp(repo);
        std::thread::sleep(std::time::Duration::from_millis(30));
        op();
        stamp(repo) != before
    }

    #[test]
    fn stamp_notices_git_operations() {
        let root = std::env::temp_dir().join("repotether-stamp-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let remote = root.join("remote.git");
        let work = root.join("work");
        run(&root, &["init", "-q", "--bare", remote.to_str().unwrap()]);
        run(&root, &["init", "-q", work.to_str().unwrap()]);
        run(&work, &["commit", "-q", "--allow-empty", "-m", "a"]);
        run(&work, &["remote", "add", "origin", remote.to_str().unwrap()]);
        run(&work, &["push", "-q", "-u", "origin", "main"]);
        run(&work, &["commit", "-q", "--allow-empty", "-m", "b"]);

        assert_eq!(stamp(&work), stamp(&work), "何もしなければ同じ");
        assert!(changes(&work, || run(&work, &["push", "-q"])), "push");
        run(&work, &["branch", "feature/x"]);
        assert!(changes(&work, || run(&work, &["branch", "-q", "-D", "feature/x"])), "階層のあるブランチの削除");
        std::fs::write(work.join("f.txt"), "x").unwrap();
        run(&work, &["add", "f.txt"]);
        assert!(changes(&work, || run(&work, &["stash", "-q"])), "stash");

        // worktree: ブランチは本体の .git にあるので、そちらの変化も拾う
        let wt = root.join("wt");
        run(&work, &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "side"]);
        assert!(changes(&wt, || run(&work, &["branch", "-q", "other"])), "worktree から見た本体のブランチの作成");
    }

    /// 早送りだけを取り込み、重なる変更・分岐では何も変えずに止まるか
    #[test]
    fn pull_fast_forwards_only() {
        let root = std::env::temp_dir().join("repotether-pull-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let remote = root.join("remote.git");
        let a = root.join("a");
        let b = root.join("b");
        let commit = |dir: &Path, file: &str, text: &str| {
            std::fs::write(dir.join(file), text).unwrap();
            run(dir, &["add", file]);
            run(dir, &["commit", "-q", "-m", text]);
        };
        run(&root, &["init", "-q", "--bare", remote.to_str().unwrap()]);
        run(&root, &["init", "-q", a.to_str().unwrap()]);
        commit(&a, "f.txt", "1");
        run(&a, &["remote", "add", "origin", remote.to_str().unwrap()]);
        run(&a, &["push", "-q", "-u", "origin", "main"]);
        run(&root, &["clone", "-q", "--branch", "main", remote.to_str().unwrap(), b.to_str().unwrap()]);

        // 最新なら何もしない
        let r = pull(&b).unwrap();
        assert_eq!((r.commits, r.before == r.after), (0, true));

        // 2 件進んだ分を取り込む。重ならない未コミットの変更 (未追跡のファイル) は残る
        commit(&a, "f.txt", "2");
        commit(&a, "g.txt", "3");
        run(&a, &["push", "-q"]);
        std::fs::write(b.join("local.txt"), "mine").unwrap();
        let r = pull(&b).unwrap();
        assert_eq!(r.commits, 2);
        assert_eq!(std::fs::read_to_string(b.join("f.txt")).unwrap(), "2");
        assert_eq!(std::fs::read_to_string(b.join("local.txt")).unwrap(), "mine");

        // 未コミットの変更と重なるときは、取り込まずに止まる (変更は残る)
        commit(&a, "f.txt", "4");
        run(&a, &["push", "-q"]);
        std::fs::write(b.join("f.txt"), "mine").unwrap();
        let err = pull(&b).unwrap_err();
        assert!(err.starts_with("未コミットの変更"), "{err}");
        assert_eq!(std::fs::read_to_string(b.join("f.txt")).unwrap(), "mine");

        // 分岐しているときも、何も変えずに止まる
        run(&b, &["checkout", "-q", "--", "f.txt"]);
        commit(&b, "h.txt", "local commit");
        let head = git(&b, &["rev-parse", "HEAD"]).unwrap();
        let err = pull(&b).unwrap_err();
        assert!(err.starts_with("ローカルとリモートが分岐"), "{err}");
        assert_eq!(git(&b, &["rev-parse", "HEAD"]).unwrap(), head);

        // 追跡先の無いブランチ・ブランチにいないときは、通信する前に止まる
        run(&b, &["checkout", "-q", "-b", "side"]);
        let err = pull(&b).unwrap_err();
        assert!(err.starts_with("追跡先のブランチが決まっていません"), "{err}");
        run(&b, &["checkout", "-q", "--detach"]);
        let err = pull(&b).unwrap_err();
        assert!(err.starts_with("ブランチにいません"), "{err}");
    }

    /// リポジトリの中の設定 (.git/config) の core.fsmonitor に書かれたコマンドを、取り込みと pull で動かさないか。
    /// zip を展開したフォルダなど、.git ごと人から来たリポジトリでは、この設定を他人が書ける
    #[test]
    fn does_not_run_fsmonitor_from_repo_config() {
        let root = std::env::temp_dir().join("repotether-fsmonitor-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let remote = root.join("remote.git");
        let work = root.join("work");
        run(&root, &["init", "-q", "--bare", remote.to_str().unwrap()]);
        run(&root, &["init", "-q", work.to_str().unwrap()]);
        std::fs::write(work.join("f.txt"), "1").unwrap();
        run(&work, &["add", "f.txt"]);
        run(&work, &["commit", "-q", "-m", "a"]);
        run(&work, &["remote", "add", "origin", remote.to_str().unwrap()]);
        run(&work, &["push", "-q", "-u", "origin", "main"]);

        let marker = root.join("marker.txt");
        let hook = format!("echo ran > '{}' #", marker.to_string_lossy().replace('\\', "/"));
        run(&work, &["config", "core.fsmonitor", &hook]);
        // この設定が本当に動くものか (動かないなら、下の検査は何も確かめていない)
        run(&work, &["status", "--porcelain"]);
        assert!(marker.is_file(), "core.fsmonitor のコマンドが動かない環境なので検査にならない");
        std::fs::remove_file(&marker).unwrap();

        let (repo, _) = inspect(&work, 30);
        assert_eq!(repo.error, None);
        assert!(!marker.exists(), "取り込みで core.fsmonitor のコマンドが動いた");

        fetch(&work).unwrap();
        pull(&work).unwrap();
        assert!(!marker.exists(), "fetch / pull で core.fsmonitor のコマンドが動いた");
    }

    /// 部分クローン (promisor remote) に見せかけたリポジトリ。remote.origin.url と、通信のときに動く設定を 1 つ書く。
    /// (作業フォルダ, HEAD の SHA, 目印のファイル) を返す。目印のファイルができたら、設定のコマンドが動いたということ
    fn promisor_repo(root: &Path, url: &str, key: &str) -> (std::path::PathBuf, String, std::path::PathBuf) {
        let _ = std::fs::remove_dir_all(root);
        std::fs::create_dir_all(root).unwrap();
        let work = root.join("work");
        run(root, &["init", "-q", work.to_str().unwrap()]);
        std::fs::write(work.join("f.txt"), "1").unwrap();
        run(&work, &["add", "f.txt"]);
        run(&work, &["commit", "-q", "-m", "a"]);
        let head = util::git(&work, &["rev-parse", "HEAD"]).unwrap().trim().to_string();
        let marker = root.join("marker.txt");
        run(&work, &["config", "remote.origin.url", url]);
        run(&work, &["config", "remote.origin.promisor", "true"]);
        run(&work, &["config", "extensions.partialClone", "origin"]);
        let cmd = format!("echo ran > '{}' #", marker.to_string_lossy().replace('\\', "/"));
        let value = if key.starts_with("alias.") { format!("!{cmd}") } else { cmd };
        run(&work, &["config", key, &value]);
        (work, head, marker)
    }

    /// 守りを付けずに git を動かし (envs だけ足す)、目印ができたか。できたら消しておく
    fn plain_runs_marker(work: &Path, marker: &Path, args: &[&str], envs: &[(&str, &str)]) -> bool {
        let _ = std::process::Command::new("git").arg("-C").arg(work).args(args).envs(envs.iter().copied()).output();
        let ran = marker.is_file();
        let _ = std::fs::remove_file(marker);
        ran
    }

    const MISSING: &str = "0123456789abcdef0123456789abcdef01234567";

    /// 無いコミットを has_commit で問うても、取り込みで手元に無い object を読んでも、git がリモートへ取りに行って
    /// そのリポジトリの core.sshCommand を動かさないか (2026-12-22 に再現した)。「無い」は Some(false) と答えるか
    #[test]
    fn does_not_lazy_fetch_with_repo_ssh_command() {
        let (work, head, marker) =
            promisor_repo(&std::env::temp_dir().join("repotether-lazy-ssh-test"), "ssh://example.invalid/x.git", "core.sshCommand");
        let verify = format!("{MISSING}^{{commit}}");
        assert!(
            plain_runs_marker(&work, &marker, &["rev-parse", "-q", "--verify", &verify], &[]),
            "lazy fetch で core.sshCommand が動かない環境なので検査にならない"
        );
        assert_eq!(has_commit(&work, MISSING), Some(false));
        assert_eq!(has_commit(&work, &head), Some(true));
        assert!(!marker.exists(), "has_commit で core.sshCommand が動いた");

        // HEAD の tree を消して、取り込み (状態・ログ) が手元に無い object を読む形にする
        let tree = util::git(&work, &["rev-parse", "HEAD^{tree}"]).unwrap().trim().to_string();
        let obj = work.join(".git/objects").join(&tree[..2]).join(&tree[2..]);
        let mut perm = std::fs::metadata(&obj).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&obj, perm).unwrap();
        std::fs::remove_file(&obj).unwrap();
        assert!(plain_runs_marker(&work, &marker, &["ls-tree", "HEAD"], &[]), "tree が無くても取りに行かない環境なので検査にならない");
        let _ = inspect(&work, 30);
        let _ = log_page(&work, "x", 0, 5, &[]);
        assert!(!marker.exists(), "取り込みで core.sshCommand が動いた");
    }

    /// 古い git (GIT_NO_LAZY_FETCH が効かない) を想定し、通信の許可を空にする方だけで止まるか。
    /// GIT_ALLOW_PROTOCOL=none だと none:: の remote helper が許され、別名 alias.remote-none のコマンドが動いた
    #[test]
    fn protocol_fallback_blocks_none_remote_helper() {
        let (work, _, marker) =
            promisor_repo(&std::env::temp_dir().join("repotether-lazy-none-test"), "none::x", "alias.remote-none");
        let verify = format!("{MISSING}^{{commit}}");
        let args = ["rev-parse", "-q", "--verify", verify.as_str()];
        assert!(plain_runs_marker(&work, &marker, &args, &[]), "none:: の別名が動かない環境なので検査にならない");
        assert!(
            plain_runs_marker(&work, &marker, &args, &[("GIT_ALLOW_PROTOCOL", "none")]),
            "GIT_ALLOW_PROTOCOL=none で止まるなら、この検査は値の違いを確かめていない"
        );
        let fallback: Vec<(&str, &str)> =
            util::GIT_NO_NETWORK_ENV.iter().copied().filter(|(k, _)| *k == "GIT_ALLOW_PROTOCOL").collect();
        assert!(!plain_runs_marker(&work, &marker, &args, &fallback), "GIT_ALLOW_PROTOCOL だけでは止まらなかった");
        assert_eq!(has_commit(&work, MISSING), Some(false));
        assert!(!marker.exists(), "has_commit で remote helper の別名が動いた");
    }

    /// log.showSignature=true と、目印を書く gpg.program をリポジトリの設定に書き、署名付きに見えるコミットを置いても、
    /// 取り込み (状態・ログ) で gpg.program を動かさないか (2026-12-22 に再現した。--format=%H の git log でも動く)
    #[test]
    fn does_not_run_gpg_program_from_repo_config() {
        let root = std::env::temp_dir().join("repotether-gpg-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let work = root.join("work");
        run(&root, &["init", "-q", work.to_str().unwrap()]);
        run(&work, &["commit", "-q", "--allow-empty", "-m", "a"]);
        let tree = util::git(&work, &["rev-parse", "HEAD^{tree}"]).unwrap().trim().to_string();
        let parent = util::git(&work, &["rev-parse", "HEAD"]).unwrap().trim().to_string();
        // gpgsig の付いたコミットを手で作る (署名の中身は偽物でよい。確かめるために gpg.program が呼ばれるかを見る)
        let body = format!(
            "tree {tree}\nparent {parent}\nauthor t <t@example.invalid> 1700000000 +0000\n\
             committer t <t@example.invalid> 1700000000 +0000\n\
             gpgsig -----BEGIN PGP SIGNATURE-----\n \n iQ==\n -----END PGP SIGNATURE-----\n\nsigned\n"
        );
        std::fs::write(root.join("c.txt"), body).unwrap();
        let signed = util::git(&work, &["hash-object", "-t", "commit", "-w", root.join("c.txt").to_str().unwrap()])
            .unwrap()
            .trim()
            .to_string();
        run(&work, &["update-ref", "refs/heads/main", &signed]);
        let marker = root.join("marker.txt");
        let gpg = root.join("fakegpg.sh");
        std::fs::write(&gpg, format!("#!/bin/sh\necho ran > '{}'\nexit 1\n", marker.to_string_lossy().replace('\\', "/")))
            .unwrap();
        run(&work, &["config", "log.showSignature", "true"]);
        run(&work, &["config", "gpg.program", &gpg.to_string_lossy().replace('\\', "/")]);
        // この設定が本当に動くものか (動かないなら、下の検査は何も確かめていない)
        let _ = std::process::Command::new("git").arg("-C").arg(&work).args(["log", "--format=%H"]).output();
        assert!(marker.is_file(), "log.showSignature で gpg.program が動かない環境なので検査にならない");
        std::fs::remove_file(&marker).unwrap();

        let (repo, _) = inspect(&work, 30);
        assert_eq!(repo.error, None);
        let page = log_page(&work, "x", 0, 5, &[]).unwrap();
        assert!(page.iter().any(|c| c.hash.starts_with(&signed[..7])), "署名付きのコミットを読んでいない");

        assert!(!marker.exists(), "取り込みで gpg.program が動いた");
    }

    /// リポジトリの中の設定で決めた filter (.gitattributes の filter=<名前> と filter.<名前>.clean / .process) の
    /// コマンドを、取り込みで動かさないか。名前に = がある・include.path で別のファイルから持ち込む・
    /// あとから持ち込んだファイルに書き足す、のどれでも
    #[test]
    fn does_not_run_filters_from_repo_config() {
        let root = std::env::temp_dir().join("repotether-filter-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let work = root.join("work");
        run(&root, &["init", "-q", work.to_str().unwrap()]);
        std::fs::write(work.join("a.txt"), "a\n").unwrap();
        std::fs::write(work.join("b.dat"), "b\n").unwrap();
        std::fs::write(work.join(".gitattributes"), "*.txt filter=x=y\n*.dat filter=inc\n").unwrap();
        run(&work, &["add", "."]);
        run(&work, &["commit", "-q", "-m", "a"]);

        let slash = |p: &Path| p.to_string_lossy().replace('\\', "/");
        let marker = root.join("marker.txt");
        let ran = || {
            let r = marker.exists();
            let _ = std::fs::remove_file(&marker);
            r
        };
        // 展開したばかりのように、git status が中身を読み直すようにする
        let touch = || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            for f in ["a.txt", "b.dat"] {
                std::fs::write(work.join(f), std::fs::read(work.join(f)).unwrap()).unwrap();
            }
        };
        run(&work, &["config", "filter.x=y.clean", &format!("echo x > '{}'; cat", slash(&marker))]);
        // 持ち込むファイルは、はじめは何も決めていない
        let extra = root.join("extra.cfg");
        std::fs::write(&extra, "[core]\n\tbare = false\n").unwrap();
        run(&work, &["config", "include.path", &slash(&extra)]);

        // この設定が本当に動くものか (動かないなら、下の検査は何も確かめていない)
        touch();
        run(&work, &["status", "--porcelain"]);
        assert!(ran(), "filter のコマンドが動かない環境なので検査にならない");

        touch();
        let (repo, _) = inspect(&work, 30);
        assert_eq!(repo.error, None);
        assert!(!ran(), "取り込みで filter.x=y.clean が動いた");

        // 読んだあとで、持ち込んだファイルに filter を書き足す (覚えた結果を使い回さないか)
        std::fs::write(&extra, format!("[filter \"inc\"]\n\tprocess = sh -c 'echo x > \"{}\"; exit 1'\n\trequired = true\n", slash(&marker))).unwrap();
        touch();
        // required の filter が失敗するので、git status 自体は失敗してよい
        let _ = std::process::Command::new("git").arg("-C").arg(&work).args(["status", "--porcelain"]).output().unwrap();
        assert!(ran(), "持ち込んだ filter が動かない環境なので検査にならない");
        touch();
        let (repo, _) = inspect(&work, 30);
        assert_eq!(repo.error, None, "required の filter を外さずに止まった");

        assert!(!ran(), "取り込みで、持ち込んだファイルの filter が動いた");
    }

    /// 標準エラーにたくさん書く子でも、パイプが詰まって止まらないか (読みながら待つ)
    #[test]
    fn run_with_timeout_drains_stderr() {
        let root = std::env::temp_dir().join("repotether-drain-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        run(&root, &["init", "-q"]);
        // git の別名 (シェル) で、標準エラーへ約 400 KB 書いてから失敗させる (フックがたくさん書くのと同じ形)。
        // 読まずに待つと、パイプが一杯になったところで子が止まり、打ち切りになる
        let noise = format!("alias.noise=!yes {} | head -n 4000 >&2; exit 3", "x".repeat(100));
        let mut cmd = std::process::Command::new("git");
        cmd.arg("-C").arg(&root).args(["-c", &noise, "noise"]);
        cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
        let err = run_with_timeout(cmd, std::time::Duration::from_secs(20)).expect("詰まって打ち切りになった");
        assert!(err.is_some_and(|e| e.len() >= 400_000));
    }
}
