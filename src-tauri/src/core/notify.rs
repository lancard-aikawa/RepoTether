//! GitHub の通知 (Notifications API) を取る。新着タブの元データ。設計は docs/inbox-design.md。
//!
//! - 取るのは GitHub で未読のもの (`all=false`)。手元の「済」などの状態は画面側で重ねる
//! - 定期の取得では 1 ページ目に前回の ETag を `If-None-Match` で付け、304 なら前回の結果をそのまま使う
//!   (304 は rate limit を減らさない)。`If-Modified-Since` は効かない (2026-12-21 に実測。200 が返り rate limit も減る)
//! - ETag は 1 ページ目のぶんだけなので、2 ページ目より後ろが GitHub で既読になっても 304 のまま気付けない。
//!   force (本人が押した「更新」) では ETag を付けずに全部を取り直す
//! - 応答の `X-Poll-Interval` (秒) より短い間隔では取りに行かない (force のときを除く)
//! - ページは位置で切られるので、ページを読む途中で既読になったものがあると、後ろのページが前にずれて 1 件取りこぼし、
//!   既読になったものが残ることがある (2026-12-21 に実際に起きた)。次の取得で直るので、手当てはしていない
//! - ここは読むだけ。既読にする・購読を外すは別の関数にし、本人の操作でだけ呼ぶ

use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::config::{Account, Config};
use super::util;

/// Notifications API の 1 ページの上限
const PER_PAGE: usize = 50;
const MAX_PAGES: usize = 20;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Notification {
    /// スレッド ID。手元の状態 (済・後で・黙) の鍵
    pub id: String,
    pub account_id: String,
    /// assign / mention / review_requested / author / comment / ci_activity / subscribed など
    pub reason: String,
    /// Issue / PullRequest / Release / CheckSuite / Discussion / Commit など
    pub subject_type: String,
    pub title: String,
    /// subject.url (API の URL)。Issue / PR の状態を取るときに使う。CheckSuite などは無い
    pub api_url: Option<String>,
    /// ブラウザで開く URL
    pub web_url: String,
    /// owner/name
    pub repo: String,
    /// リポジトリのページ (https://github.com/owner/name)。手元のリポジトリとの照合に使う
    pub repo_url: String,
    pub updated_at: String,
    pub unread: bool,
    pub last_read_at: Option<String>,
    /// Issue / PR の状態: open / closed / merged。取れなかった (見られない・種類が違う) ものは None
    pub state: Option<String>,
    /// Issue を閉じた理由 (completed / not_planned / duplicate)。PR と開いているものは None
    pub state_reason: Option<String>,
    /// state を読んだときの updated_at。今の updated_at と同じなら読み直さない
    pub state_for: Option<String>,
}

/// アカウント 1 つ分の取得結果
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountInbox {
    pub account_id: String,
    pub label: String,
    /// 最後に取りに行った時刻 (304 でも進める)
    pub fetched_at: Option<String>,
    /// 1 ページ目の応答の ETag。次の定期の取得で If-None-Match に付ける
    pub etag: Option<String>,
    /// 応答の X-Poll-Interval (秒)
    pub poll_interval: Option<u64>,
    /// etag を取ったときの participating。設定を変えたら If-None-Match を付けない
    pub participating: bool,
    pub items: Vec<Notification>,
    /// 最後の取得の失敗。成功すれば消える。失敗しても items は前回のまま残す
    pub error: Option<String>,
    /// Issue / PR の状態を読めなかったときの理由。通知は取れているので error とは分ける (状態の分からないものは新着に出す)
    pub state_error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Inbox {
    pub accounts: Vec<AccountInbox>,
}

pub enum Fetched {
    NotModified { poll_interval: Option<u64> },
    Items { items: Vec<Notification>, etag: Option<String>, poll_interval: Option<u64> },
}

/// 新着を取るアカウント: 有効な GitHub のアカウントのうち、設定の inbox.accountsOff に無いもの
pub fn target_accounts(cfg: &Config) -> Vec<&Account> {
    cfg.accounts
        .iter()
        .filter(|a| a.enabled && a.kind == "github" && !cfg.inbox.accounts_off.contains(&a.id))
        .collect()
}

/// 全アカウントを取り直す。force でなければ、前回から間隔 (設定と X-Poll-Interval の長い方) が経っていないものは取らない。
/// 対象から外れたアカウントの結果は捨てる
pub async fn refresh(cfg: &Config, prev: Inbox, force: bool) -> Inbox {
    let now = Utc::now();
    let mut out = Inbox::default();
    for a in target_accounts(cfg) {
        let mut acc = prev
            .accounts
            .iter()
            .find(|x| x.account_id == a.id)
            .cloned()
            .unwrap_or_else(|| AccountInbox { account_id: a.id.clone(), ..Default::default() });
        acc.label = if a.label.is_empty() { a.kind.clone() } else { a.label.clone() };
        if !force && !is_due(&acc, cfg.inbox.interval_min, now) {
            out.accounts.push(acc);
            continue;
        }
        let etag = if !force && acc.participating == cfg.inbox.participating { acc.etag.clone() } else { None };
        // トークンは資格情報マネージャー (または gh) から、呼ぶ直前に読む
        let account = a.resolve_token().map(|token| Account { token, ..a.clone() });
        let result = match &account {
            Ok(account) => fetch(account, cfg.inbox.participating, etag.as_deref()).await,
            Err(e) => Err(e.clone()),
        };
        acc.fetched_at = Some(now.to_rfc3339());
        match result {
            Ok(Fetched::NotModified { poll_interval }) => {
                acc.poll_interval = poll_interval.or(acc.poll_interval);
                acc.error = None;
            }
            Ok(Fetched::Items { items, etag, poll_interval }) => {
                acc.items = carry_states(items, &acc.items);
                acc.etag = etag;
                acc.poll_interval = poll_interval;
                acc.participating = cfg.inbox.participating;
                acc.error = None;
            }
            Err(e) => acc.error = Some(e),
        }
        // 通知が取れたら、状態の古いもの・まだ無いものだけ読む (304 のときも、前回読めなかった分を読む)
        if acc.error.is_none() {
            if let Ok(account) = &account {
                acc.state_error = fill_states(account, &mut acc.items).await.err();
            }
        }
        out.accounts.push(acc);
    }
    out
}

fn is_due(acc: &AccountInbox, interval_min: u32, now: DateTime<Utc>) -> bool {
    let Some(last) = acc.fetched_at.as_deref().and_then(|t| DateTime::parse_from_rfc3339(t).ok()) else {
        return true;
    };
    let wait = (u64::from(interval_min) * 60).max(acc.poll_interval.unwrap_or(0));
    now.signed_duration_since(last).num_seconds() >= wait as i64
}

/// 1 アカウントの未読の通知を取る。account.token は解決済みのもの。if_none_match は前回の 1 ページ目の ETag
pub async fn fetch(account: &Account, participating: bool, if_none_match: Option<&str>) -> Result<Fetched, String> {
    if account.kind != "github" {
        return Err(format!("通知を取れるのは GitHub だけです: {}", account.kind));
    }
    let token = account.token.trim();
    if token.is_empty() {
        return Err("通知を読むにはトークンか gh のログインが必要です".into());
    }
    let base = api_base(&account.base_url);
    let client = reqwest::Client::builder()
        .user_agent("RepoTether")
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;

    let mut items = vec![];
    let mut etag = None;
    let mut poll_interval = None;
    for page in 1..=MAX_PAGES {
        let mut req = client
            .get(format!("{base}/notifications"))
            .query(&[
                ("all", "false".to_string()),
                ("participating", participating.to_string()),
                ("per_page", PER_PAGE.to_string()),
                ("page", page.to_string()),
            ])
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .bearer_auth(token);
        // 1 ページ目にだけ付ける (変わっていなければ 304 で終わる)
        if page == 1 {
            if let Some(s) = if_none_match {
                req = req.header("If-None-Match", s);
            }
        }
        let resp = req.send().await.map_err(|e| format!("接続できません: {e}"))?;
        let status = resp.status();
        let header = |k: &str| resp.headers().get(k).and_then(|v| v.to_str().ok()).map(|v| v.to_string());
        if page == 1 {
            poll_interval = header("x-poll-interval").and_then(|v| v.parse().ok());
            etag = header("etag");
        }
        if status.as_u16() == 304 {
            return Ok(Fetched::NotModified { poll_interval });
        }
        if !status.is_success() {
            let sso = header("x-github-sso");
            let body = resp.text().await.unwrap_or_default();
            return Err(error_message(status.as_u16(), sso.as_deref(), &body));
        }
        let page_items: Vec<Value> = resp.json().await.map_err(|e| format!("応答を読めません: {e}"))?;
        let n = page_items.len();
        items.extend(page_items.iter().filter_map(|v| parse(&account.id, v)));
        if n < PER_PAGE {
            break;
        }
    }
    Ok(Fetched::Items { items: dedup_by_id(items), etag, poll_interval })
}

/// 同じ通知を 1 件にする。ページを順に読む途中で新しい通知が来ると、境目がずれて同じ通知が 2 つのページに入る。
/// 画面は ID を鍵に並べるので、重なると描けない。先に出た方 (新しい方のページ) を残す
fn dedup_by_id(items: Vec<Notification>) -> Vec<Notification> {
    let mut seen = std::collections::HashSet::new();
    items.into_iter().filter(|n| seen.insert(n.id.clone())).collect()
}

/// 1 回の GraphQL で問う Issue / PR の数
const STATE_BATCH: usize = 50;

/// 取り直した通知に、前回読んだ状態を移す。updated_at が変わっていないものだけ (変わったら閉じた・開き直したかもしれない)
fn carry_states(mut items: Vec<Notification>, prev: &[Notification]) -> Vec<Notification> {
    let old: std::collections::HashMap<&str, &Notification> = prev.iter().map(|n| (n.id.as_str(), n)).collect();
    for n in &mut items {
        if let Some(p) = old.get(n.id.as_str()) {
            if p.state.is_some() && p.state_for.as_deref() == Some(n.updated_at.as_str()) {
                n.state = p.state.clone();
                n.state_reason = p.state_reason.clone();
                n.state_for = p.state_for.clone();
            }
        }
    }
    items
}

/// Issue / PR の番号 (subject.url の末尾の `/issues/{n}` か `/pulls/{n}`)
fn subject_number(n: &Notification) -> Option<u64> {
    if n.subject_type != "Issue" && n.subject_type != "PullRequest" {
        return None;
    }
    let url = n.api_url.as_deref()?;
    let (head, num) = url.rsplit_once('/')?;
    if !(head.ends_with("/issues") || head.ends_with("/pulls")) {
        return None;
    }
    num.parse().ok()
}

/// 状態を読み直すべきか: Issue / PR で、まだ読んでいないか、読んだ後に更新があった
fn needs_state(n: &Notification) -> bool {
    subject_number(n).is_some() && (n.state.is_none() || n.state_for.as_deref() != Some(n.updated_at.as_str()))
}

/// q0: repository(owner:"o", name:"n") { issueOrPullRequest(number: 1) {...} } を並べた 1 つの問い
fn states_query(targets: &[(String, String, u64)]) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let mut out = String::from("query{");
    for (j, (o, n, num)) in targets.iter().enumerate() {
        out.push_str(&format!(
            "q{j}:repository(owner:{},name:{}){{issueOrPullRequest(number:{num}){{__typename ...on Issue{{state stateReason}} ...on PullRequest{{state}}}}}} ",
            q(o),
            q(n)
        ));
    }
    out.push('}');
    out
}

/// 応答の data.q{j} から (状態, 閉じた理由)。どちらも小文字にする。見られないものは None
fn parse_state(v: &Value, j: usize) -> Option<(String, Option<String>)> {
    let x = v.get("data")?.get(format!("q{j}"))?.get("issueOrPullRequest")?;
    let state = s(x, "state")?.to_lowercase();
    let reason = if state == "closed" { s(x, "stateReason").map(|r| r.to_lowercase()) } else { None };
    Some((state, reason))
}

/// 状態の古い Issue / PR の状態を、GraphQL でまとめて読む。見られないものは None のまま (画面は新着に出す)。
/// 全体が失敗したときだけ Err (通知はそのまま使える)
async fn fill_states(account: &Account, items: &mut [Notification]) -> Result<(), String> {
    let idx: Vec<usize> = (0..items.len()).filter(|&i| needs_state(&items[i])).collect();
    if idx.is_empty() {
        return Ok(());
    }
    let client = reqwest::Client::builder()
        .user_agent("RepoTether")
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let url = super::remote::graphql_url(&account.base_url);
    for chunk in idx.chunks(STATE_BATCH) {
        let targets: Vec<(String, String, u64)> = chunk
            .iter()
            .filter_map(|&i| {
                let (o, n) = items[i].repo.split_once('/')?;
                Some((o.to_string(), n.to_string(), subject_number(&items[i])?))
            })
            .collect();
        // repo に / が無いものは無い (parse で full_name を入れている) が、数が合わなければ読まない
        if targets.len() != chunk.len() {
            continue;
        }
        let body = serde_json::json!({ "query": states_query(&targets) });
        let resp = client
            .post(&url)
            .bearer_auth(account.token.trim())
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Issue / PR の状態を読めません: {e}"))?;
        let status = resp.status();
        let v: Value = resp.json().await.map_err(|e| format!("Issue / PR の状態の応答を読めません: {e}"))?;
        if !status.is_success() || v.get("data").is_none_or(|d| d.is_null()) {
            let msg = v.pointer("/errors/0/message").or_else(|| v.get("message")).and_then(|m| m.as_str()).unwrap_or("");
            return Err(format!("Issue / PR の状態を読めません: {status} {}", util::truncate_chars(msg, 200)));
        }
        for (j, &i) in chunk.iter().enumerate() {
            if let Some((state, reason)) = parse_state(&v, j) {
                let n = &mut items[i];
                n.state = Some(state);
                n.state_reason = reason;
                n.state_for = Some(n.updated_at.clone());
            }
        }
    }
    Ok(())
}

/// GitHub に書く操作。本人が「済」「黙」を押し、設定で GitHub への書き込みを入れているときだけ呼ぶ
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ThreadOp {
    /// 既読にする (`PATCH /notifications/threads/{id}`)。GitHub の API には未読へ戻す操作が無い
    MarkRead,
    /// 購読を外す (`PUT /notifications/threads/{id}/subscription` に `{"ignored": true}`)。
    /// 新しい動きがあっても通知が来なくなる
    Ignore,
}

/// スレッド ID は数字だけ (URL に入れるので確かめる)
pub fn is_thread_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_digit())
}

/// 1 つのスレッドに書く。account.token は解決済みのもの
pub async fn write_thread(account: &Account, thread_id: &str, op: ThreadOp) -> Result<(), String> {
    if account.kind != "github" {
        return Err(format!("通知に書けるのは GitHub だけです: {}", account.kind));
    }
    if !is_thread_id(thread_id) {
        return Err(format!("スレッド ID の形ではありません: {thread_id}"));
    }
    let token = account.token.trim();
    if token.is_empty() {
        return Err("通知に書くにはトークンか gh のログインが必要です".into());
    }
    let base = api_base(&account.base_url);
    let client = reqwest::Client::builder()
        .user_agent("RepoTether")
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let req = match op {
        ThreadOp::MarkRead => client.patch(format!("{base}/notifications/threads/{thread_id}")),
        ThreadOp::Ignore => client
            .put(format!("{base}/notifications/threads/{thread_id}/subscription"))
            .json(&serde_json::json!({ "ignored": true })),
    };
    let resp = req
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| format!("接続できません: {e}"))?;
    let status = resp.status();
    // 既読: 205 Reset Content (304 は既に既読)
    if op == ThreadOp::MarkRead && (status.is_success() || status.as_u16() == 304) {
        return Ok(());
    }
    // 購読: 200 でも外れていないことがある (CI の結果の通知など、購読の無いスレッドは
    // "ignored": false のまま返る。2026-12-21 に実測)。応答を見て、外れていなければそう知らせる
    if op == ThreadOp::Ignore && status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return ignore_result(&body);
    }
    let sso = resp.headers().get("x-github-sso").and_then(|v| v.to_str().ok()).map(|v| v.to_string());
    let body = resp.text().await.unwrap_or_default();
    Err(error_message(status.as_u16(), sso.as_deref(), &body))
}

/// 購読を外した応答 (thread subscription) を読む。ignored が真になっていなければ、外れていない
fn ignore_result(body: &str) -> Result<(), String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("応答を読めません: {e}"))?;
    if v.get("ignored").and_then(|x| x.as_bool()) == Some(true) {
        Ok(())
    } else {
        Err("GitHub は購読を外しませんでした (CI の結果の通知など、購読の無いスレッドは外せません)。手元では黙のままです".into())
    }
}

fn api_base(base_url: &str) -> String {
    let b = base_url.trim().trim_end_matches('/');
    if b.is_empty() { "https://api.github.com".to_string() } else { b.to_string() }
}

/// 失敗の理由を、直し方が分かる文にする
fn error_message(status: u16, sso: Option<&str>, body: &str) -> String {
    let hint = match status {
        401 => "トークンが無効か期限切れです".to_string(),
        403 if sso.is_some() => {
            // x-github-sso: required; url=https://github.com/orgs/.../sso?authorization_request=...
            let url = sso.and_then(|s| s.split("url=").nth(1)).unwrap_or("");
            format!("組織の SSO の許可が要ります。トークンを SSO で許可してください {url}").trim_end().to_string()
        }
        403 | 404 => {
            "通知を読めません。fine-grained token は通知の API に使えないので、classic token (notifications か repo のスコープ) か gh のログインを使ってください"
                .to_string()
        }
        _ => String::new(),
    };
    let body = util::truncate_chars(body.trim(), 200);
    if hint.is_empty() { format!("{status}: {body}") } else { format!("{status} {hint}: {body}") }
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(|x| x.to_string())
}

/// 応答の 1 件を Notification にする。id かリポジトリが無いものは捨てる
pub fn parse(account_id: &str, v: &Value) -> Option<Notification> {
    let id = s(v, "id")?;
    let repo_v = v.get("repository")?;
    let repo = s(repo_v, "full_name")?;
    let repo_url = s(repo_v, "html_url").unwrap_or_default();
    let subject = v.get("subject");
    let api_url = subject.and_then(|x| s(x, "url"));
    let subject_type = subject.and_then(|x| s(x, "type")).unwrap_or_default();
    Some(Notification {
        id,
        account_id: account_id.to_string(),
        reason: s(v, "reason").unwrap_or_default(),
        web_url: web_url(api_url.as_deref(), &repo, &repo_url, &subject_type),
        subject_type,
        title: subject.and_then(|x| s(x, "title")).unwrap_or_default(),
        api_url,
        repo,
        repo_url,
        updated_at: s(v, "updated_at").unwrap_or_default(),
        unread: v.get("unread").and_then(|x| x.as_bool()).unwrap_or(false),
        last_read_at: s(v, "last_read_at"),
        ..Default::default()
    })
}

/// subject.url (API) から、ブラウザで開く URL を作る。
/// API の URL の `/repos/{owner}/{name}` より後ろを、リポジトリのページの後ろに付け替える
/// (github.com でも GitHub Enterprise でも、リポジトリのページの URL を元にするのでホストを考えなくてよい)
pub fn web_url(api_url: Option<&str>, repo: &str, repo_url: &str, subject_type: &str) -> String {
    let fallback = match subject_type {
        "CheckSuite" => "/actions",
        "Discussion" => "/discussions",
        "Release" => "/releases",
        _ => "",
    };
    let marker = format!("/repos/{repo}/");
    let tail = api_url.and_then(|u| u.find(&marker).map(|i| &u[i + marker.len()..]));
    let Some(tail) = tail else {
        return format!("{repo_url}{fallback}");
    };
    let mut parts = tail.splitn(2, '/');
    let (kind, rest) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let path = match (kind, rest) {
        ("issues", r) if !r.is_empty() => format!("/issues/{r}"),
        ("pulls", r) if !r.is_empty() => format!("/pull/{r}"),
        ("commits", r) if !r.is_empty() => format!("/commit/{r}"),
        // releases/{数字の ID} はページの URL にならない (ページはタグ名)
        _ => fallback.to_string(),
    };
    format!("{repo_url}{path}")
}

pub fn load(path: &Path) -> Inbox {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save(path: &Path, inbox: &Inbox) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string(inbox).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "id": "123",
            "unread": true,
            "reason": "assign",
            "updated_at": "2026-12-18T10:13:52Z",
            "last_read_at": null,
            "subject": {
                "title": "帳票の端数処理",
                "url": "https://api.github.com/repos/o/r/issues/412",
                "latest_comment_url": null,
                "type": "Issue"
            },
            "repository": { "full_name": "o/r", "html_url": "https://github.com/o/r" }
        })
    }

    #[test]
    fn parses_a_notification() {
        let n = parse("acc2", &sample()).unwrap();
        assert_eq!(n.id, "123");
        assert_eq!(n.account_id, "acc2");
        assert_eq!(n.reason, "assign");
        assert_eq!(n.subject_type, "Issue");
        assert_eq!(n.title, "帳票の端数処理");
        assert_eq!(n.repo, "o/r");
        assert_eq!(n.web_url, "https://github.com/o/r/issues/412");
        assert!(n.unread);
        assert_eq!(n.last_read_at, None);
    }

    #[test]
    fn keeps_one_of_each_thread_across_shifted_pages() {
        let one = |id: &str, title: &str| {
            let mut v = sample();
            v["id"] = json!(id);
            v["subject"]["title"] = json!(title);
            parse("a", &v).unwrap()
        };
        let items = vec![one("1", "new"), one("2", "b"), one("1", "old"), one("3", "c")];
        let got: Vec<(String, String)> = dedup_by_id(items).into_iter().map(|n| (n.id, n.title)).collect();
        assert_eq!(got, vec![("1".into(), "new".into()), ("2".into(), "b".into()), ("3".into(), "c".into())]);
    }

    #[test]
    fn carries_state_only_while_updated_at_is_the_same() {
        let mut a = parse("a", &sample()).unwrap();
        a.updated_at = "t1".into();
        let mut prev = a.clone();
        prev.state = Some("closed".into());
        prev.state_reason = Some("completed".into());
        prev.state_for = Some("t1".into());
        let got = carry_states(vec![a.clone()], &[prev.clone()]);
        assert_eq!(got[0].state.as_deref(), Some("closed"));
        assert_eq!(got[0].state_reason.as_deref(), Some("completed"));
        assert!(!needs_state(&got[0]));
        // 更新があったら読み直す (開き直したかもしれない)
        a.updated_at = "t2".into();
        let got = carry_states(vec![a], &[prev]);
        assert_eq!(got[0].state, None);
        assert!(needs_state(&got[0]));
    }

    #[test]
    fn subject_numbers_only_for_issues_and_prs() {
        let mut n = parse("a", &sample()).unwrap();
        assert_eq!(subject_number(&n), Some(412));
        n.subject_type = "PullRequest".into();
        n.api_url = Some("https://api.github.com/repos/o/r/pulls/7".into());
        assert_eq!(subject_number(&n), Some(7));
        n.subject_type = "CheckSuite".into();
        assert_eq!(subject_number(&n), None);
        n.subject_type = "Issue".into();
        n.api_url = None;
        assert_eq!(subject_number(&n), None);
        n.api_url = Some("https://api.github.com/repos/o/r/releases/9".into());
        assert_eq!(subject_number(&n), None);
    }

    #[test]
    fn states_query_and_parse() {
        let q = states_query(&[("o".into(), "a\"b".into(), 12)]);
        assert!(q.starts_with("query{q0:repository(owner:\"o\",name:\"a\\\"b\"){issueOrPullRequest(number:12)"));
        assert!(q.contains("...on PullRequest{state}"));
        let v = json!({
            "data": {
                "q0": { "issueOrPullRequest": { "__typename": "Issue", "state": "CLOSED", "stateReason": "NOT_PLANNED" } },
                "q1": { "issueOrPullRequest": { "__typename": "PullRequest", "state": "MERGED" } },
                "q2": { "issueOrPullRequest": { "__typename": "Issue", "state": "OPEN", "stateReason": "REOPENED" } },
                "q3": null
            },
            "errors": [{ "message": "Could not resolve to a Repository" }]
        });
        assert_eq!(parse_state(&v, 0), Some(("closed".into(), Some("not_planned".into()))));
        assert_eq!(parse_state(&v, 1), Some(("merged".into(), None)));
        assert_eq!(parse_state(&v, 2), Some(("open".into(), None)));
        assert_eq!(parse_state(&v, 3), None);
    }

    #[test]
    fn drops_items_without_id_or_repository() {
        let mut v = sample();
        v.as_object_mut().unwrap().remove("id");
        assert!(parse("a", &v).is_none());
        let mut v = sample();
        v.as_object_mut().unwrap().remove("repository");
        assert!(parse("a", &v).is_none());
    }

    #[test]
    fn builds_web_urls() {
        let r = "https://github.com/o/r";
        let api = |t: &str| format!("https://api.github.com/repos/o/r/{t}");
        assert_eq!(web_url(Some(&api("pulls/9")), "o/r", r, "PullRequest"), "https://github.com/o/r/pull/9");
        assert_eq!(web_url(Some(&api("commits/abc")), "o/r", r, "Commit"), "https://github.com/o/r/commit/abc");
        assert_eq!(web_url(Some(&api("releases/555")), "o/r", r, "Release"), "https://github.com/o/r/releases");
        assert_eq!(web_url(None, "o/r", r, "CheckSuite"), "https://github.com/o/r/actions");
        assert_eq!(web_url(None, "o/r", r, "Discussion"), "https://github.com/o/r/discussions");
        assert_eq!(web_url(None, "o/r", r, "Unknown"), "https://github.com/o/r");
        // GitHub Enterprise: API の URL の形が違っても、リポジトリのページを元にする
        let ghe = "https://ghe.example.com/o/r";
        assert_eq!(
            web_url(Some("https://ghe.example.com/api/v3/repos/o/r/issues/3"), "o/r", ghe, "Issue"),
            "https://ghe.example.com/o/r/issues/3"
        );
    }

    #[test]
    fn explains_errors() {
        assert!(error_message(401, None, "").contains("無効か期限切れ"));
        assert!(error_message(403, None, "Resource not accessible").contains("classic token"));
        let m = error_message(403, Some("required; url=https://github.com/orgs/x/sso?a=1"), "");
        assert!(m.contains("SSO") && m.contains("https://github.com/orgs/x/sso?a=1"));
        assert_eq!(error_message(500, None, " oops "), "500: oops");
    }

    #[test]
    fn waits_for_the_longer_interval() {
        let now = Utc::now();
        let at = |secs: i64| Some((now - chrono::Duration::seconds(secs)).to_rfc3339());
        let acc = |fetched: Option<String>, poll: Option<u64>| AccountInbox { fetched_at: fetched, poll_interval: poll, ..Default::default() };
        assert!(is_due(&acc(None, None), 5, now));
        assert!(!is_due(&acc(at(60), None), 5, now));
        assert!(is_due(&acc(at(301), None), 5, now));
        // X-Poll-Interval の方が長ければそちらを待つ
        assert!(!is_due(&acc(at(301), Some(600)), 5, now));
        assert!(is_due(&acc(at(601), Some(600)), 5, now));
    }

    #[test]
    fn ignore_must_really_be_set() {
        assert!(ignore_result(r#"{"subscribed":false,"ignored":true,"reason":null}"#).is_ok());
        // CI の結果の通知で実際に返ってきた形 (200 だが外れていない)
        let ci = r#"{"subscribed":false,"ignored":false,"reason":null,"created_at":null,"url":"https://api.github.com/notifications/threads/1/subscription"}"#;
        assert!(ignore_result(ci).unwrap_err().contains("外しませんでした"));
        assert!(ignore_result("not json").is_err());
    }

    #[test]
    fn thread_ids_are_digits_only() {
        assert!(is_thread_id("28125688178"));
        assert!(!is_thread_id(""));
        assert!(!is_thread_id("12/../x"));
        assert!(!is_thread_id("12?a=1"));
        assert!(!is_thread_id(&"1".repeat(33)));
    }

    #[test]
    fn only_enabled_github_accounts_not_turned_off() {
        let mut cfg = Config::default();
        let acc = |id: &str, kind: &str, enabled: bool| Account { id: id.into(), kind: kind.into(), enabled, ..Default::default() };
        cfg.accounts = vec![acc("g1", "github", true), acc("g2", "github", false), acc("t1", "gogs", true), acc("g3", "github", true)];
        cfg.inbox.accounts_off = vec!["g3".into()];
        let ids: Vec<_> = target_accounts(&cfg).iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["g1"]);
    }
}
