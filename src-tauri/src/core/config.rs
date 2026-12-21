use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{gh, secrets, util};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// リポジトリを探すフォルダ
    pub roots: Vec<String>,
    /// roots から何階層下まで探すか
    pub scan_depth: u32,
    /// Claude のセッションで使ったフォルダが git リポジトリなら、roots の外でも対象にする
    pub include_session_folders: bool,
    /// Claude Code のログの場所。None なら ~/.claude/projects
    pub claude_dir: Option<String>,
    /// コミットを何日前まで読むか
    pub history_days: u32,
    /// 「自分のコミット」とみなすメールアドレス
    pub author_emails: Vec<String>,
    pub accounts: Vec<Account>,
    /// クローン先の既定の親フォルダ
    pub clone_root: Option<String>,
    /// 一覧から外すリポジトリ (LocalRepo.id または RemoteRepo.key)
    pub hidden: Vec<String>,
    /// プロジェクトに付けたタグ。キーは hidden と同じ。タグは "仕事/客先/案件" のように / で 3 階層まで
    pub tags: BTreeMap<String, Vec<String>>,
    /// 作ったタグの一覧。プロジェクトが付いていなくても、削除するまで残す
    pub tag_defs: Vec<String>,
    /// スター (お気に入り) を付けたプロジェクト。キーは hidden と同じ
    pub starred: Vec<String>,
    /// SessionVault の場所。sessionvault.exe か、Claude History Viewer のフォルダ (同梱の SessionVault を Python で呼ぶ)。
    /// None なら PATH の sessionvault.exe
    pub sessionvault_path: Option<String>,
    /// LockWatch (lock ファイルの脆弱性を調べる CLI) のリポジトリのフォルダ。None なら使わない
    /// (targets.json を書かず、脆弱性のタブも出さない)
    pub lockwatch_path: Option<String>,
    /// ToolKeeper (PC に入れた道具の版を調べる CLI) のリポジトリのフォルダ。None なら使わない
    /// (道具のタブには使い始め方だけを出す)
    pub toolkeeper_path: Option<String>,
    /// 外部ツール。VS Code / 端末 / フォルダ / Claude のボタンの横に並べ、プロジェクトのフォルダを渡して起動する
    pub external_tools: Vec<ExternalTool>,
    /// プロジェクトの関連ページ (サービスの管理画面など)。キーは hidden と同じ
    pub links: BTreeMap<String, Vec<Link>>,
    /// 社員向けの脆弱性の一覧に載せる場所。ホスト (gogs.example.com) かホスト/所有者 (github.com/example)。
    /// リモートがここに当てはまるリポジトリを、当てはまった文字を見出しにして載せる (LockWatch の targets.json の share)
    pub share_locations: Vec<String>,
    /// 廃止の印を付けたプロジェクト (LocalRepo.id)。更新しないと決めたもの。LockWatch で照合しない
    pub retired: Vec<String>,
    /// 確定した言語の版。LocalRepo.id → 言語 (php / node) → 版 ("8.2.20")。LockWatch の targets.json の runtimes
    pub runtimes: BTreeMap<String, BTreeMap<String, String>>,
    /// 起動を確かめた開発サーバーのコマンド (repotether.toml の [[dev]])。projectfile::approval_key の形。
    /// フォルダ・作業フォルダ・コマンドのどれかが変われば、もう一度確かめる
    pub dev_approved: Vec<String>,
    /// 新着タブ (GitHub の通知)
    pub inbox: InboxConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InboxConfig {
    /// 新着を取らないアカウント (Account.id)。既定では有効な GitHub のアカウントを全部取る
    pub accounts_off: Vec<String>,
    /// 関わったもの (担当・言及・依頼・自分の・返信) だけを取る。watch だけで来る通知を取らない
    pub participating: bool,
    /// 取りに行く間隔 (分)。GitHub の X-Poll-Interval より短くはしない
    pub interval_min: u32,
    /// 取捨選択の規則。上から順に見て、最初に合ったものの action を使う。どれにも合わなければ出す。
    /// 判定は画面側 (src/lib/inbox.ts の classify)
    pub rules: Vec<InboxRule>,
    /// 「Claude」で最初に渡す指示の雛形。{url} {type} {reason} {repo} が入る。空なら既定 (src/lib/inbox.ts の DEFAULT_PROMPT)。
    /// 端末のシェルを通るので、使える文字は launch::safe_prompt のとおり
    pub prompt_template: String,
    /// 「済」で GitHub の通知も既読にする (既定は切: 手元だけ)
    pub mark_read_on_done: bool,
    /// 「黙」で GitHub のスレッドの購読も外す (ignored にする。既定は切: 手元だけ)
    pub ignore_on_mute: bool,
}

impl Default for InboxConfig {
    fn default() -> Self {
        InboxConfig { accounts_off: vec![], participating: false, interval_min: 5, rules: vec![], prompt_template: String::new(), mark_read_on_done: false, ignore_on_mute: false }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InboxRule {
    /// owner/name の glob (* だけ使える。大文字小文字は区別しない)。空なら全部
    pub repo: String,
    /// 通知の reason (assign / mention など)。空なら全部
    pub reason: Vec<String>,
    /// subject.type (Issue / PullRequest など)。空なら全部
    pub r#type: Vec<String>,
    /// 件名の正規表現。空なら見ない
    pub title: String,
    /// show / dim / hide
    pub action: String,
    /// 覚え書き (画面に出すだけ)
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Link {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExternalTool {
    pub id: String,
    /// ボタンに出す名前
    pub label: String,
    /// プログラムの場所 (PATH にあれば名前だけでもよい)
    pub command: String,
    /// 引数。{path} がフォルダのパスになる。{path} が無ければ最後にフォルダのパスを足す
    pub args: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Account {
    pub id: String,
    /// "github" / "gogs" / "gitea"
    pub kind: String,
    pub label: String,
    /// GitHub は空なら https://api.github.com。Gogs / Gitea はサーバーの URL (例: https://git.example.com)
    pub base_url: String,
    /// トークンなしで公開リポジトリだけ取るときのユーザー名
    pub user: String,
    /// 認証の方法。"token" (資格情報マネージャーのトークン) / "gh" (GitHub CLI のログインを借りる。GitHub のみ)
    pub auth: String,
    /// 画面から受け取る新しいトークン (書き込み専用)。保存時に資格情報マネージャーへ移し、
    /// 設定ファイルには書かない。画面にも返さない
    #[serde(skip_serializing_if = "String::is_empty")]
    pub token: String,
    /// 資格情報マネージャーにトークンがあるか
    pub has_token: bool,
    /// 画面からの「トークンを消す」指示 (保存時に処理して false に戻す)
    #[serde(skip_serializing_if = "is_false")]
    pub clear_token: bool,
    pub enabled: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Account {
    /// API を呼ぶときのトークン。資格情報マネージャーから読む。
    /// 資格情報マネージャーに手で登録したものも使えるよう、has_token に関係なく探す
    pub fn resolve_token(&self) -> Result<String, String> {
        if self.kind == "github" && self.auth == "gh" {
            return gh::token(&gh::host_of(&self.base_url));
        }
        if !self.token.trim().is_empty() {
            return Ok(self.token.trim().to_string());
        }
        match secrets::get(&secrets::target(&self.id))? {
            Some(t) => Ok(t),
            None if self.has_token => {
                Err("資格情報マネージャーにトークンがありません。設定で入れ直してください".into())
            }
            None => Ok(String::new()),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            roots: default_roots(),
            scan_depth: 3,
            include_session_folders: true,
            claude_dir: None,
            history_days: 365,
            author_emails: global_git_email().into_iter().collect(),
            accounts: vec![],
            clone_root: None,
            hidden: vec![],
            tags: BTreeMap::new(),
            tag_defs: vec![],
            starred: vec![],
            sessionvault_path: None,
            lockwatch_path: None,
            toolkeeper_path: None,
            external_tools: vec![],
            links: BTreeMap::new(),
            share_locations: vec![],
            retired: vec![],
            runtimes: BTreeMap::new(),
            dev_approved: vec![],
            inbox: InboxConfig::default(),
        }
    }
}

impl Config {
    /// 無ければ既定値。読めないときは既定値で起動するが、次の保存で上書きして
    /// トークンなどを失わないよう、元のファイルを config.broken.json に退避する。
    pub fn load(path: &Path) -> Config {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Config::default();
        };
        match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
            Ok(c) => c,
            Err(e) => {
                let backup = path.with_file_name("config.broken.json");
                let _ = std::fs::copy(path, &backup);
                eprintln!("{} を読めません ({e})。{} に退避しました", path.display(), backup.display());
                Config::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    /// 画面から来たトークンの変更を資格情報マネージャーに反映し、設定からはトークンを消す。
    /// prev にあって self に無いアカウントのトークンも消す。
    pub fn store_secrets(&mut self, prev: &Config) -> Result<(), String> {
        for a in &mut self.accounts {
            let target = secrets::target(&a.id);
            if a.clear_token {
                secrets::delete(&target)?;
                a.has_token = false;
            } else if !a.token.trim().is_empty() {
                let user = if a.user.is_empty() { &a.label } else { &a.user };
                secrets::set(&target, user, a.token.trim())?;
                a.has_token = true;
            }
            a.token.clear();
            a.clear_token = false;
        }
        for old in &prev.accounts {
            if !self.accounts.iter().any(|a| a.id == old.id) {
                secrets::delete(&secrets::target(&old.id))?;
            }
        }
        Ok(())
    }

    /// 以前の版で平文のトークンが入っていれば、資格情報マネージャーへ移す。移したら true
    pub fn migrate_plaintext_tokens(&mut self) -> Result<bool, String> {
        if !self.accounts.iter().any(|a| !a.token.trim().is_empty()) {
            return Ok(false);
        }
        let prev = self.clone();
        self.store_secrets(&prev)?;
        Ok(true)
    }

    /// 画面に渡す形。トークンは含めない。has_token は資格情報マネージャーに実際にあるかで決める
    /// (手で登録した・手で消した場合も画面の表示が合うように)
    pub fn for_view(&self) -> Config {
        let mut c = self.clone();
        for a in &mut c.accounts {
            a.token.clear();
            a.clear_token = false;
            // 認証の方法を選べるようになる前のアカウントはトークン
            if a.auth.is_empty() {
                a.auth = "token".into();
            }
            if let Ok(found) = secrets::get(&secrets::target(&a.id)) {
                a.has_token = found.is_some();
            }
        }
        c
    }

    pub fn claude_projects_dir(&self) -> Option<PathBuf> {
        match &self.claude_dir {
            Some(d) if !d.trim().is_empty() => Some(PathBuf::from(d)),
            _ => util::home_dir().map(|h| h.join(".claude").join("projects")),
        }
    }
}

/// よくある置き場所のうち、実在するものを既定の探索先にする。
fn default_roots() -> Vec<String> {
    let mut cands: Vec<PathBuf> = vec![];
    if let Some(h) = util::home_dir() {
        cands.push(h.join("Repos"));
        cands.push(h.join("source").join("repos"));
        cands.push(h.join("src"));
        // macOS でよく使われる場所
        if cfg!(target_os = "macos") {
            cands.push(h.join("Developer"));
            cands.push(h.join("Projects"));
            cands.push(h.join("code"));
        }
    }
    if cfg!(windows) {
        for d in ['C', 'D', 'E', 'F'] {
            cands.push(PathBuf::from(format!("{d}:\\Repos")));
        }
    }
    let mut out: Vec<String> = vec![];
    for c in cands {
        if c.is_dir() {
            let s = util::display_path(&c.to_string_lossy());
            if !out.iter().any(|o| util::path_key(o) == util::path_key(&s)) {
                out.push(s);
            }
        }
    }
    out
}

fn global_git_email() -> Option<String> {
    let mut cmd = std::process::Command::new("git");
    cmd.args(["config", "--global", "user.email"]);
    util::hide_window(&mut cmd);
    let out = cmd.output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn account(id: &str, token: &str) -> Account {
        Account { id: id.into(), kind: "github".into(), token: token.into(), enabled: true, ..Default::default() }
    }

    #[test]
    fn plaintext_token_moves_to_secret_store_and_leaves_file() {
        let id = "test-migrate";
        let target = secrets::target(id);
        let mut cfg = Config { accounts: vec![account(id, "ghp_plain")], ..Default::default() };

        assert!(cfg.migrate_plaintext_tokens().unwrap());
        assert!(cfg.accounts[0].has_token);
        assert_eq!(cfg.accounts[0].token, "");
        assert_eq!(secrets::get(&target).unwrap().as_deref(), Some("ghp_plain"));
        assert_eq!(cfg.accounts[0].resolve_token().unwrap(), "ghp_plain");

        // 設定ファイルにはトークンも clearToken も書かれない
        let dir = std::env::temp_dir().join("repotether-config-test");
        let path = dir.join("config.json");
        cfg.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("ghp_plain"));
        assert!(!text.contains("\"token\""));
        assert!(!text.contains("clearToken"));
        assert!(Config::load(&path).accounts[0].has_token);

        // 消す指示
        let prev = cfg.clone();
        cfg.accounts[0].clear_token = true;
        cfg.store_secrets(&prev).unwrap();
        assert!(!cfg.accounts[0].has_token);
        assert_eq!(secrets::get(&target).unwrap(), None);

        // アカウントを消したらトークンも消える
        let mut with = Config { accounts: vec![account(id, "ghp_again")], ..Default::default() };
        with.store_secrets(&Config::default()).unwrap();
        let mut without = Config { accounts: vec![], ..Default::default() };
        without.store_secrets(&with).unwrap();
        assert_eq!(secrets::get(&target).unwrap(), None);

        let _ = std::fs::remove_dir_all(dir);
    }
}
