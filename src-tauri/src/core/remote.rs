//! GitHub / Gogs / Gitea からリポジトリ一覧を取る。
//!
//! トークンがあれば自分が見られる全リポジトリ (`/user/repos`)、
//! 無ければ user の公開リポジトリ (`/users/{user}/repos`) を取る。
//! Gogs の API は Gitea と同じ形 (`/api/v1/...`) で、`Authorization: token <t>` を受け付ける。

use serde_json::Value;

use super::config::Account;
use super::model::RemoteRepo;
use super::util;

const PAGE_LIMIT: usize = 50;
const MAX_PAGES: usize = 40;

pub async fn fetch(account: &Account) -> Result<Vec<RemoteRepo>, String> {
    let client = reqwest::Client::builder()
        .user_agent("RepoTether")
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;

    let token = account.token.trim();
    let user = account.user.trim();
    if token.is_empty() && user.is_empty() {
        return Err("トークンかユーザー名のどちらかが必要です".into());
    }

    let (base, kind) = match account.kind.as_str() {
        "github" => {
            let b = account.base_url.trim().trim_end_matches('/');
            (if b.is_empty() { "https://api.github.com".to_string() } else { b.to_string() }, Kind::GitHub)
        }
        "gogs" | "gitea" => {
            let b = account.base_url.trim().trim_end_matches('/');
            if b.is_empty() {
                return Err("サーバーの URL が必要です".into());
            }
            (format!("{b}/api/v1"), Kind::Gitea)
        }
        k => return Err(format!("未対応の種類です: {k}")),
    };

    let list_path = if token.is_empty() {
        format!("{base}/users/{user}/repos")
    } else {
        format!("{base}/user/repos")
    };

    let mut repos: Vec<RemoteRepo> = vec![];
    let mut seen = std::collections::HashSet::new();
    for page in 1..=MAX_PAGES {
        let mut req = client.get(&list_path);
        req = match kind {
            Kind::GitHub => {
                let mut q = vec![("per_page", "100".to_string()), ("page", page.to_string())];
                if !token.is_empty() {
                    q.push(("affiliation", "owner,collaborator,organization_member".into()));
                }
                req.query(&q).header("Accept", "application/vnd.github+json")
            }
            Kind::Gitea => req.query(&[("page", page.to_string()), ("limit", PAGE_LIMIT.to_string())]),
        };
        if !token.is_empty() {
            req = match kind {
                Kind::GitHub => req.bearer_auth(token),
                Kind::Gitea => req.header("Authorization", format!("token {token}")),
            };
        }
        let resp = req.send().await.map_err(|e| format!("接続できません: {e}"))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            let hint = match status.as_u16() {
                401 | 403 if token.is_empty() => " (このサーバーはトークンが必要です)",
                401 => " (トークンが無効か期限切れです)",
                404 if token.is_empty() => " (ユーザー名か URL を確認してください)",
                _ => "",
            };
            return Err(format!("{status}{hint}: {}", util::truncate_chars(body.trim(), 200)));
        }
        let items: Vec<Value> = resp.json().await.map_err(|e| format!("応答を読めません: {e}"))?;
        let n = items.len();
        let mut added = 0;
        for v in items {
            if let Some(r) = to_repo(&account.id, &v) {
                if seen.insert(r.key.clone()) {
                    repos.push(r);
                    added += 1;
                }
            }
        }
        // Gogs はページ指定を無視して毎回全件を返すので、新しいものが無ければ終わる
        let page_size = if matches!(kind, Kind::GitHub) { 100 } else { PAGE_LIMIT };
        if n < page_size || added == 0 {
            break;
        }
    }
    Ok(repos)
}

/// GraphQL で 1 回に問うリポジトリの数
const HEADS_BATCH: usize = 50;

/// GitHub の各リポジトリの既定ブランチの先頭のコミット (SHA と時刻) を GraphQL でまとめて取り、repos に書く。
/// REST の一覧には先頭の SHA が無く、1 件ずつ問うと API の回数を使うため。トークンが要る (GraphQL は匿名では使えない)。
/// 見られないリポジトリ (SSO の許可が無いなど) は空のまま残す。全体が失敗したときだけ Err
pub async fn default_heads(account: &Account, repos: &mut [RemoteRepo]) -> Result<(), String> {
    let token = account.token.trim();
    if account.kind != "github" || token.is_empty() {
        return Ok(());
    }
    let client = reqwest::Client::builder()
        .user_agent("RepoTether")
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let url = graphql_url(&account.base_url);
    let idx: Vec<usize> = (0..repos.len()).filter(|&i| repos[i].account_id == account.id).collect();
    for chunk in idx.chunks(HEADS_BATCH) {
        let names: Vec<(String, String)> = chunk.iter().map(|&i| owner_name(&repos[i])).collect();
        let body = serde_json::json!({ "query": heads_query(&names) });
        let resp = client
            .post(&url)
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("既定ブランチの先頭を取れません: {e}"))?;
        let status = resp.status();
        let v: Value = resp.json().await.map_err(|e| format!("既定ブランチの先頭の応答を読めません: {e}"))?;
        if !status.is_success() || v.get("data").is_none_or(|d| d.is_null()) {
            let msg = v.pointer("/errors/0/message").or_else(|| v.get("message")).and_then(|m| m.as_str()).unwrap_or("");
            return Err(format!("既定ブランチの先頭を取れません: {status} {}", util::truncate_chars(msg, 200)));
        }
        for (j, &i) in chunk.iter().enumerate() {
            if let Some((branch, head, at)) = parse_head(&v, j) {
                let r = &mut repos[i];
                if r.default_branch.is_none() {
                    r.default_branch = Some(branch);
                }
                r.default_head = Some(head);
                r.default_head_at = at;
            }
        }
    }
    Ok(())
}

/// api.github.com なら /graphql。GitHub Enterprise Server (https://<host>/api/v3) なら https://<host>/api/graphql
pub(super) fn graphql_url(base_url: &str) -> String {
    let b = base_url.trim().trim_end_matches('/');
    if b.is_empty() {
        "https://api.github.com/graphql".into()
    } else if let Some(host) = b.strip_suffix("/api/v3") {
        format!("{host}/api/graphql")
    } else {
        format!("{b}/graphql")
    }
}

fn owner_name(r: &RemoteRepo) -> (String, String) {
    match r.full_name.split_once('/') {
        Some((o, n)) => (o.to_string(), n.to_string()),
        None => (r.owner.clone(), r.name.clone()),
    }
}

/// r0: repository(owner:"o", name:"n") { ... } を並べた 1 つの問い。名前は JSON の文字列の書き方で引用する (GraphQL の文字列と同じ)
fn heads_query(names: &[(String, String)]) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let mut out = String::from("query{");
    for (j, (o, n)) in names.iter().enumerate() {
        out.push_str(&format!(
            "r{j}:repository(owner:{},name:{}){{defaultBranchRef{{name target{{oid ...on Commit{{committedDate}}}}}}}} ",
            q(o),
            q(n)
        ));
    }
    out.push('}');
    out
}

/// 応答の data.r{j} から (ブランチ名, SHA, 時刻)。空のリポジトリ・見られないものは None
fn parse_head(v: &Value, j: usize) -> Option<(String, String, Option<String>)> {
    let r = v.get("data")?.get(format!("r{j}"))?.get("defaultBranchRef")?;
    let branch = s(r, "name")?;
    let target = r.get("target")?;
    Some((branch, s(target, "oid")?, s(target, "committedDate")))
}

#[derive(Clone, Copy)]
enum Kind {
    GitHub,
    Gitea,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(|x| x.to_string())
}

fn b(v: &Value, k: &str) -> bool {
    v.get(k).and_then(|x| x.as_bool()).unwrap_or(false)
}

fn to_repo(account_id: &str, v: &Value) -> Option<RemoteRepo> {
    let clone_url = s(v, "clone_url");
    let html_url = s(v, "html_url");
    let key = clone_url
        .as_deref()
        .and_then(util::remote_key)
        .or_else(|| html_url.as_deref().and_then(util::remote_key))?;
    let full_name = s(v, "full_name").unwrap_or_default();
    let owner = v
        .get("owner")
        .and_then(|o| s(o, "login").or_else(|| s(o, "username")))
        .or_else(|| full_name.split('/').next().map(|x| x.to_string()))
        .unwrap_or_default();
    Some(RemoteRepo {
        account_id: account_id.to_string(),
        key,
        name: s(v, "name").unwrap_or_default(),
        full_name,
        owner,
        description: s(v, "description"),
        html_url,
        clone_url,
        ssh_url: s(v, "ssh_url"),
        private: b(v, "private"),
        fork: b(v, "fork"),
        archived: b(v, "archived"),
        default_branch: s(v, "default_branch"),
        updated_at: s(v, "updated_at").or_else(|| s(v, "updated")),
        pushed_at: s(v, "pushed_at"),
        default_head: None,
        default_head_at: None,
        language: s(v, "language"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphql_url_for_github_and_enterprise() {
        assert_eq!(graphql_url(""), "https://api.github.com/graphql");
        assert_eq!(graphql_url("https://api.github.com/"), "https://api.github.com/graphql");
        assert_eq!(graphql_url("https://ghe.example.com/api/v3"), "https://ghe.example.com/api/graphql");
    }

    #[test]
    fn heads_query_quotes_names() {
        let q = heads_query(&[("lancard-aikawa".into(), "RepoTether".into()), ("o".into(), "a\"b".into())]);
        assert!(q.starts_with("query{r0:repository(owner:\"lancard-aikawa\",name:\"RepoTether\")"));
        assert!(q.contains("r1:repository(owner:\"o\",name:\"a\\\"b\")"));
        assert!(q.contains("...on Commit{committedDate}"));
    }

    #[test]
    fn parse_head_reads_branch_sha_and_date() {
        let v: Value = serde_json::json!({
            "data": {
                "r0": { "defaultBranchRef": { "name": "main", "target": { "oid": "abc123", "committedDate": "2026-12-21T01:00:00Z" } } },
                "r1": { "defaultBranchRef": null },
                "r2": null
            },
            "errors": [{ "message": "Resource protected by organization SAML enforcement" }]
        });
        assert_eq!(parse_head(&v, 0), Some(("main".into(), "abc123".into(), Some("2026-12-21T01:00:00Z".into()))));
        assert_eq!(parse_head(&v, 1), None); // 空のリポジトリ
        assert_eq!(parse_head(&v, 2), None); // 見られない
        assert_eq!(parse_head(&v, 3), None);
    }

    #[test]
    fn owner_name_from_full_name() {
        let r = RemoteRepo { full_name: "lancardcomdev/a-lamo-web".into(), ..Default::default() };
        assert_eq!(owner_name(&r), ("lancardcomdev".into(), "a-lamo-web".into()));
    }
}
