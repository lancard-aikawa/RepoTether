pub mod core;
mod launch;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager, State};

use crate::core::config::Config;
use crate::core::model::Snapshot;
use crate::core::util;

struct AppState {
    config: Mutex<Config>,
    config_path: PathBuf,
    cache_dir: PathBuf,
    refreshing: AtomicBool,
    /// pull しているリポジトリ (path_key)。このあいだは読み直しを始めない (同じリポジトリを同時に触らないように)
    pulling: Mutex<std::collections::HashSet<String>>,
    /// 画面に渡した取り込み結果にあるリポジトリ (path_key)。pull してよい場所かを、ファイルを読み直さずに確かめる
    known_repos: Mutex<std::collections::HashSet<String>>,
    /// LockWatch のデータの場所。Python を起動して聞くので、設定の「LockWatch の場所」ごとに覚えておく
    lockwatch_locations: Mutex<Option<(String, core::lockwatch::Locations)>>,
    /// ToolKeeper のデータの場所。同じく Python を起動して聞くので、設定の「ToolKeeper の場所」ごとに覚えておく
    toolkeeper_data: Mutex<Option<(String, PathBuf)>>,
    /// 新着 (GitHub の通知) を取りに行っている最中か。重ねて取りに行かない
    inbox_refreshing: AtomicBool,
}

impl AppState {
    fn snapshot_path(&self) -> PathBuf {
        self.cache_dir.join("snapshot.json")
    }

    fn inbox_path(&self) -> PathBuf {
        self.cache_dir.join("inbox.json")
    }

    /// 画面に渡す取り込み結果のリポジトリを覚える
    fn remember_repos(&self, snap: &Snapshot) {
        *self.known_repos.lock().unwrap() = snap.repos.iter().map(|r| util::path_key(&r.path)).collect();
    }

    /// LockWatch の呼び方と場所。設定で決めていなければ None
    fn lockwatch(&self) -> Result<Option<(core::lockwatch::Runner, core::lockwatch::Locations)>, String> {
        let Some(dir) = self.config.lock().unwrap().lockwatch_path.clone().filter(|p| !p.trim().is_empty()) else {
            return Ok(None);
        };
        let runner = core::lockwatch::resolve(&dir)?;
        if let Some((d, l)) = self.lockwatch_locations.lock().unwrap().as_ref() {
            if *d == dir {
                return Ok(Some((runner, l.clone())));
            }
        }
        let l = core::lockwatch::locations(&runner)?;
        *self.lockwatch_locations.lock().unwrap() = Some((dir, l.clone()));
        Ok(Some((runner, l)))
    }
}

/// 取り込み結果から targets.json の中身を作り、変わっていれば書く
fn write_lockwatch_targets(
    state: &AppState,
    snap: &Snapshot,
) -> Result<Option<(core::lockwatch::Runner, core::lockwatch::Locations, Vec<(String, core::lockwatch::Target)>)>, String> {
    let Some((runner, loc)) = state.lockwatch()? else { return Ok(None) };
    let (hidden, share, retired, runtimes) = {
        let c = state.config.lock().unwrap();
        (c.hidden.clone(), c.share_locations.clone(), c.retired.clone(), c.runtimes.clone())
    };
    let rules = core::lockwatch::Rules { hidden: &hidden, share: &share, retired: &retired, runtimes: Some(&runtimes) };
    let targets = core::lockwatch::build_targets(&snap.repos, &snap.remote_repos, rules);
    let list: Vec<core::lockwatch::Target> = targets.iter().map(|(_, t)| t.clone()).collect();
    core::lockwatch::write_targets(&loc.targets, &list)?;
    Ok(Some((runner, loc, targets)))
}

/// 脆弱性の結果 (LockWatch の latest.json) を、手元のリポジトリごとにして返す
fn lockwatch_report(state: &AppState) -> core::lockwatch::VulnReport {
    let fail = |e: String| core::lockwatch::VulnReport { configured: true, error: Some(e), ..Default::default() };
    let Some(snap) = core::load_snapshot(&state.snapshot_path()) else {
        return match state.lockwatch() {
            Ok(None) => Default::default(),
            _ => fail("まだ取り込んでいません".into()),
        };
    };
    match write_lockwatch_targets(state, &snap) {
        Ok(None) => Default::default(),
        Err(e) => fail(e),
        Ok(Some((_, loc, targets))) => match core::lockwatch::read_latest(&loc.latest()) {
            Ok(latest) => {
                let auto = core::lockwatch::read_auto(&loc.auto_assess());
                core::lockwatch::VulnReport {
                    locations: Some(loc),
                    ..core::lockwatch::report(&targets, latest.as_ref(), auto.as_ref())
                }
            }
            Err(e) => core::lockwatch::VulnReport { locations: Some(loc), ..fail(e) },
        },
    }
}

/// 脆弱性の結果。LockWatch を使わない設定なら configured: false
#[tauri::command]
async fn lockwatch_results(app: AppHandle) -> Result<core::lockwatch::VulnReport, String> {
    tauri::async_runtime::spawn_blocking(move || lockwatch_report(&app.state::<AppState>()))
        .await
        .map_err(|e| e.to_string())
}

/// LocalRepo.id から、LockWatch の呼び方と LockWatch での id を決める。
/// その前に targets.json を今の一覧にそろえる (新しく見つかったリポジトリも --id で選べるように)
fn lockwatch_target(state: &AppState, repo_id: &str) -> Result<(core::lockwatch::Runner, String), String> {
    let snap = core::load_snapshot(&state.snapshot_path()).ok_or("まだ取り込んでいません")?;
    let (runner, _, targets) = write_lockwatch_targets(state, &snap)?.ok_or("設定で LockWatch の場所を決めてください")?;
    let (_, t) = targets
        .iter()
        .find(|(id, _)| id == repo_id)
        .ok_or("このリポジトリは LockWatch の対象にありません (非表示にしたものは対象外です)")?;
    Ok((runner, t.id.clone()))
}

/// 画面から渡された場所か、無ければ設定の LockWatch の場所
fn lockwatch_dir(state: &AppState, path: Option<String>) -> Result<String, String> {
    match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => Ok(p),
        None => state
            .config
            .lock()
            .unwrap()
            .lockwatch_path
            .clone()
            .filter(|p| !p.trim().is_empty())
            .ok_or_else(|| "LockWatch の場所が決まっていません".to_string()),
    }
}

/// LockWatch が使える状態か。path を渡せばその場所 (設定の画面で保存前に確かめる)、無ければ設定の場所。
/// 設定の場所なら、覚えているデータの場所もこの答えで更新する (LockWatch の画面で場所を変えたときのため)
#[tauri::command]
async fn lockwatch_status(app: AppHandle, path: Option<String>) -> Result<core::lockwatch::Status, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let dir = lockwatch_dir(&state, path)?;
        let status = core::lockwatch::status(&core::lockwatch::resolve(&dir)?)?;
        let configured = state.config.lock().unwrap().lockwatch_path.clone();
        if configured.as_deref().map(str::trim) == Some(dir.trim()) {
            let loc = core::lockwatch::Locations {
                data_dir: PathBuf::from(&status.data_dir),
                targets: PathBuf::from(&status.targets),
            };
            *state.lockwatch_locations.lock().unwrap() = Some((dir, loc));
        }
        Ok(status)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// LockWatch の画面 (lockwatch gui) を開く。設定を変えたら、戻ってきてから「確かめる」で読み直す
#[tauri::command]
async fn lockwatch_open_gui(app: AppHandle, path: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let dir = lockwatch_dir(&state, path)?;
        // LockWatch の画面で場所を変えるかもしれないので、覚えている場所は捨てて次に聞き直す
        *state.lockwatch_locations.lock().unwrap() = None;
        core::lockwatch::open_gui(&core::lockwatch::resolve(&dir)?)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---- ToolKeeper (PC に入れた道具の版。見るだけ) ----

/// 画面から渡された場所か、無ければ設定の ToolKeeper の場所
fn toolkeeper_dir(state: &AppState, path: Option<String>) -> Result<String, String> {
    match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => Ok(p),
        None => state
            .config
            .lock()
            .unwrap()
            .toolkeeper_path
            .clone()
            .filter(|p| !p.trim().is_empty())
            .ok_or_else(|| "ToolKeeper の場所が決まっていません".to_string()),
    }
}

/// ToolKeeper の結果 (check.json)。データの場所は status で聞いて、設定の場所ごとに覚えておく
fn toolkeeper_report(state: &AppState) -> core::toolkeeper::ToolsReport {
    use core::toolkeeper::ToolsReport;
    let Ok(dir) = toolkeeper_dir(state, None) else { return ToolsReport::default() };
    let fail = |e: String| ToolsReport { configured: true, error: Some(e), check: None };
    let cached = state.toolkeeper_data.lock().unwrap().clone().filter(|(d, _)| *d == dir).map(|(_, p)| p);
    let data = match cached {
        Some(p) => p,
        None => {
            let status = match core::toolkeeper::resolve(&dir).and_then(|r| core::toolkeeper::status(&r)) {
                Ok(s) => s,
                Err(e) => return fail(e),
            };
            let p = PathBuf::from(&status.data_dir);
            *state.toolkeeper_data.lock().unwrap() = Some((dir, p.clone()));
            p
        }
    };
    match core::toolkeeper::read_check(&data.join("check.json")) {
        Ok(check) => ToolsReport { configured: true, error: None, check },
        Err(e) => fail(e),
    }
}

#[tauri::command]
async fn toolkeeper_results(app: AppHandle) -> Result<core::toolkeeper::ToolsReport, String> {
    tauri::async_runtime::spawn_blocking(move || toolkeeper_report(&app.state::<AppState>()))
        .await
        .map_err(|e| e.to_string())
}

/// ToolKeeper が使える状態か。path を渡せばその場所 (保存前に確かめる)、無ければ設定の場所。
/// 設定の場所なら、覚えているデータの場所もこの答えで更新する (ToolKeeper の画面で場所を変えたときのため)
#[tauri::command]
async fn toolkeeper_status(app: AppHandle, path: Option<String>) -> Result<core::toolkeeper::Status, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let dir = toolkeeper_dir(&state, path)?;
        let status = core::toolkeeper::status(&core::toolkeeper::resolve(&dir)?)?;
        let configured = state.config.lock().unwrap().toolkeeper_path.clone();
        if configured.as_deref().map(str::trim) == Some(dir.trim()) {
            *state.toolkeeper_data.lock().unwrap() = Some((dir, PathBuf::from(&status.data_dir)));
        }
        Ok(status)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// ToolKeeper の画面を開く。道具の更新はそこでする (RepoTether からは update を呼ばない)
#[tauri::command]
async fn toolkeeper_open_gui(app: AppHandle, path: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let dir = toolkeeper_dir(&state, path)?;
        // ToolKeeper の画面で場所を変えるかもしれないので、覚えている場所は捨てて次に聞き直す
        *state.toolkeeper_data.lock().unwrap() = None;
        core::toolkeeper::open_gui(&core::toolkeeper::resolve(&dir)?)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---- Offstage (apps/offstage) ----

/// Offstage が見つかるかと、summary.json の印の数。Offstage が無ければ exe: None
#[tauri::command]
async fn offstage_status() -> Result<core::offstage::Status, String> {
    tauri::async_runtime::spawn_blocking(core::offstage::status).await.map_err(|e| e.to_string())
}

/// 同時に 2 つ走らせない
static OFFSTAGE_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 裏で Offstage に取り込ませ (窓は出ない)、終わったら読み直した状態を返す。Offstage が無ければ何もしない
#[tauri::command]
async fn offstage_refresh() -> Result<core::offstage::Status, String> {
    use std::sync::atomic::Ordering;
    tauri::async_runtime::spawn_blocking(|| {
        let Some(exe) = core::offstage::locate() else { return Ok(core::offstage::status()) };
        if OFFSTAGE_RUNNING.swap(true, Ordering::SeqCst) {
            return Ok(core::offstage::status());
        }
        let r = core::offstage::run_refresh(&exe);
        OFFSTAGE_RUNNING.store(false, Ordering::SeqCst);
        r.map(|_| core::offstage::status())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Offstage の画面を開く。repo を渡せば、そのリポジトリで絞って開く
#[tauri::command]
fn offstage_open(repo: Option<String>) -> Result<(), String> {
    let exe = core::offstage::locate().ok_or("Offstage が見つかりません")?;
    core::offstage::open(&exe, repo.as_deref())
}

// ---- RepoTether から入れる道具 (LockWatch・ToolKeeper、docs/tools-install.md) ----

fn tool_spec(id: &str) -> Result<&'static core::tools::Spec, String> {
    core::tools::spec(id).ok_or_else(|| format!("知らない道具です: {id}"))
}

/// 入れた版と入れる場所 (ネットにはつながない)
#[tauri::command]
fn tool_info(id: String) -> Result<core::tools::Info, String> {
    core::tools::info(tool_spec(&id)?)
}

/// GitHub の Release の最新版 (入れられる版と大きさ)
#[tauri::command]
async fn tool_latest(id: String) -> Result<core::tools::Latest, String> {
    let spec = tool_spec(&id)?;
    core::tools::latest(&core::tools::client()?, spec).await
}

/// 入れる・更新を同時に 2 つ走らせない
static TOOL_INSTALLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 最新版を入れる (入れてあれば、設定とデータを残して入れ替える)。LockWatch なら、PATH に無ければ osv-scanner も隣に置く。
/// 場所の設定は画面の側で書く (このあと「LockWatch の場所」などに dir を入れて保存する)
#[tauri::command]
async fn tool_install(id: String) -> Result<core::tools::Info, String> {
    use std::sync::atomic::Ordering;
    let spec = tool_spec(&id)?;
    if TOOL_INSTALLING.swap(true, Ordering::SeqCst) {
        return Err("ほかの道具を入れているところです。終わるまで待ってください".into());
    }
    let r = async {
        let client = core::tools::client()?;
        let info = core::tools::install_latest(&client, spec).await?;
        if spec.id == core::tools::LOCKWATCH.id {
            let dir = PathBuf::from(&info.dir);
            if core::tools::osv_needed(&dir) {
                core::tools::install_osv(&client, &dir)
                    .await
                    .map_err(|e| format!("LockWatch は入れましたが、osv-scanner を入れられません: {e}"))?;
            }
        }
        Ok(info)
    }
    .await;
    TOOL_INSTALLING.store(false, Ordering::SeqCst);
    r
}

/// 社員向けの一覧 (LockWatch の report --share) を書いて、index.html を既定のブラウザで開く。
/// 先に targets.json を今の一覧と設定にそろえる (載せる場所・廃止の印を変えた直後でも効くように)
#[tauri::command]
async fn lockwatch_share(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let snap = core::load_snapshot(&state.snapshot_path()).ok_or("まだ取り込んでいません")?;
        let (runner, loc, _) = write_lockwatch_targets(&state, &snap)?.ok_or("LockWatch の場所が決まっていません")?;
        let index = core::lockwatch::share_report(&runner, &loc)?;
        // explorer / open / xdg-open にファイルを渡すと、既定のアプリ (ブラウザ) で開く
        launch::folder(&index)?;
        Ok(util::display_path(&index.to_string_lossy()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 診断書 (LockWatch の report --html) を書いて、既定のブラウザで開く。書いたファイルの場所を返す。
/// repo_id (LocalRepo.id) があればそのリポジトリの診断書だけ、無ければ全部と一覧 (index.html)。hide は画面の「隠す」
#[tauri::command]
async fn lockwatch_report_html(app: AppHandle, hide: Vec<String>, repo_id: Option<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let snap = core::load_snapshot(&state.snapshot_path()).ok_or("まだ取り込んでいません")?;
        let (runner, loc, targets) = write_lockwatch_targets(&state, &snap)?.ok_or("LockWatch の場所が決まっていません")?;
        let target_id = match &repo_id {
            Some(rid) => Some(
                targets
                    .iter()
                    .find(|(id, _)| id == rid)
                    .map(|(_, t)| t.id.clone())
                    .ok_or("このリポジトリは LockWatch の対象にありません (非表示にしたものは対象外です)")?,
            ),
            None => None,
        };
        let path = core::lockwatch::html_report(&runner, &loc, &hide, target_id.as_deref())?;
        launch::folder(&path)?;
        Ok(util::display_path(&path.to_string_lossy()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 「今すぐ調べる」の事前チェック: 今照合したら前回の結果がそのまま返るか (照合はしない)
#[tauri::command]
async fn lockwatch_check(app: AppHandle, repo_id: String) -> Result<core::lockwatch::Check, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (runner, id) = lockwatch_target(&app.state::<AppState>(), &repo_id)?;
        core::lockwatch::check_one(&runner, &id)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// そのリポジトリだけ LockWatch で照合し直す (`lockwatch scan --id`)。repo_id は LocalRepo.id。
/// fresh ならキャッシュを使わない
#[tauri::command]
async fn lockwatch_scan(app: AppHandle, repo_id: String, fresh: Option<bool>) -> Result<core::lockwatch::VulnReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let (runner, id) = lockwatch_target(&state, &repo_id)?;
        core::lockwatch::scan_one(&runner, &id, fresh.unwrap_or(false))?;
        Ok(lockwatch_report(&state))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 前回の「影響を調べる」の HTML (無ければ exists: false)。Claude は動かさない
#[tauri::command]
async fn lockwatch_assess_last(app: AppHandle, repo_id: String) -> Result<core::lockwatch::Assessed, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (runner, id) = lockwatch_target(&app.state::<AppState>(), &repo_id)?;
        core::lockwatch::assess_last(&runner, &id)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// そのリポジトリの脆弱性がビルド・リリースにどう効くかを LockWatch から Claude Code に調べさせ、
/// 書いた HTML を既定のブラウザで開く (数分かかる)。again が false なら調べずに前回の HTML を開く
#[tauri::command]
async fn lockwatch_assess(app: AppHandle, repo_id: String, again: bool) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (runner, id) = lockwatch_target(&app.state::<AppState>(), &repo_id)?;
        let path = if again {
            core::lockwatch::assess_one(&runner, &id)?
        } else {
            let last = core::lockwatch::assess_last(&runner, &id)?;
            if !last.exists {
                return Err("まだ調べていません".into());
            }
            PathBuf::from(last.path)
        };
        launch::folder(&path)?;
        Ok(util::display_path(&path.to_string_lossy()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 診断の後に増えた脆弱性を自動で調べた分の HTML (LockWatch の design.md §7.4) を既定のブラウザで開く。調べはしない
#[tauri::command]
async fn lockwatch_assess_open_new(app: AppHandle, repo_id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (runner, id) = lockwatch_target(&app.state::<AppState>(), &repo_id)?;
        let last = core::lockwatch::assess_last(&runner, &id)?;
        let path = PathBuf::from(last.new_html.ok_or_else(|| "自動で調べた分はまだありません".to_string())?);
        launch::folder(&path)?;
        Ok(util::display_path(&path.to_string_lossy()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// トークンは返さない (資格情報マネージャーにあるかどうかだけ)
#[tauri::command]
fn get_config(state: State<AppState>) -> Config {
    state.config.lock().unwrap().for_view()
}

/// 新しいトークンや削除の指示があれば資格情報マネージャーに反映してから、トークン抜きで保存する
#[tauri::command]
fn save_config(state: State<AppState>, mut config: Config) -> Result<Config, String> {
    let prev = state.config.lock().unwrap().clone();
    config.store_secrets(&prev)?;
    config.save(&state.config_path)?;
    *state.config.lock().unwrap() = config.clone();
    Ok(config.for_view())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Readme {
    name: String,
    content: String,
    markdown: bool,
    truncated: bool,
}

/// リポジトリ直下の README を読む。フォルダ直下の README という名前のファイルしか読まない。
/// 日本語版 (README.ja.md など) があればそちらを先に使う。無ければ None
#[tauri::command]
fn read_readme(path: String) -> Result<Option<Readme>, String> {
    const MAX: usize = 1024 * 1024;
    const ORDER: &[&str] = &[
        "readme.ja.md",
        "readme_ja.md",
        "readme.md",
        "readme.markdown",
        "readme.rst",
        "readme.txt",
        "readme",
    ];
    let dir = Path::new(&path);
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(format!("フォルダではありません: {path}"));
    }
    let files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    for want in ORDER {
        let Some(f) = files
            .iter()
            .find(|f| f.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == *want))
        else {
            continue;
        };
        let bytes = std::fs::read(f).map_err(|e| e.to_string())?;
        let truncated = bytes.len() > MAX;
        let content = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX)]).into_owned();
        return Ok(Some(Readme {
            name: f.file_name().unwrap().to_string_lossy().into_owned(),
            content,
            markdown: want.ends_with(".md") || want.ends_with(".markdown"),
            truncated,
        }));
    }
    Ok(None)
}

/// リポジトリの根の repotether.toml / repotether.local.toml (関連ページと開発サーバー)。無ければ中身が空
#[tauri::command]
fn read_project_file(path: String) -> Result<core::projectfile::ProjectFile, String> {
    let dir = Path::new(&path);
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(format!("フォルダではありません: {path}"));
    }
    Ok(core::projectfile::read(dir))
}

/// repotether.toml の雛形 (package.json・vite.config・firebase.json・wrangler の設定と、アプリで登録した関連ページから)
#[tauri::command]
fn suggest_project_file(path: String, links: Vec<(String, String)>) -> Result<String, String> {
    let dir = Path::new(&path);
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(format!("フォルダではありません: {path}"));
    }
    Ok(core::projectfile::suggest(dir, &links))
}

#[derive(serde::Serialize)]
struct Created {
    path: String,
    notes: Vec<String>,
}

/// 雛形を書き出す (自分で「作成」を押したときだけ)。すでにあれば書かない
#[tauri::command]
fn create_project_file(path: String, local: bool, content: String, exclude: bool) -> Result<Created, String> {
    let dir = Path::new(&path);
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(format!("フォルダではありません: {path}"));
    }
    let (path, notes) = core::projectfile::create(dir, local, &content, exclude)?;
    Ok(Created { path: util::display_path(&path), notes })
}

/// プロジェクトのアイコン (フォルダの中のアプリのアイコンらしい画像) の中身。無ければ空。
/// 画像の種類は画面の側で中身から見分ける
#[tauri::command]
async fn repo_icon(path: String) -> Result<tauri::ipc::Response, String> {
    let dir = PathBuf::from(&path);
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(format!("フォルダではありません: {path}"));
    }
    // 一覧の行の数だけ同時に呼ばれるので、ファイルを探して読む処理は非同期の実行スレッドを塞がないよう別スレッドで
    let bytes = tauri::async_runtime::spawn_blocking(move || match core::icon::find(&dir) {
        Some(f) => std::fs::read(f).map_err(|e| e.to_string()),
        None => Ok(vec![]),
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(tauri::ipc::Response::new(bytes))
}

/// 詳細パネルの「次の 10 件」: 期間に関係なく、skip 件目から limit 件のコミット。
/// mine_only なら設定の「自分のメールアドレス」のものだけ
#[tauri::command]
async fn repo_log(
    state: State<'_, AppState>,
    path: String,
    skip: u32,
    limit: u32,
    mine_only: bool,
) -> Result<Vec<core::model::Commit>, String> {
    let p = PathBuf::from(&path);
    if !p.is_absolute() || !core::discover::is_repo(&p) {
        return Err(format!("git のリポジトリではありません: {path}"));
    }
    let authors = if mine_only { state.config.lock().unwrap().author_emails.clone() } else { vec![] };
    let id = util::path_key(&path);
    tauri::async_runtime::spawn_blocking(move || core::git::log_page(&p, &id, skip, limit, &authors))
        .await
        .map_err(|e| e.to_string())?
}

fn existing_dir(path: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(util::display_path(path));
    if !p.is_absolute() || !p.is_dir() {
        return Err(format!("フォルダがありません: {path}"));
    }
    Ok(p)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DevStart {
    started: bool,
    /// まだ確かめていないコマンドなら、確かめたあと設定の devApproved に入れるキー
    approval_key: Option<String>,
}

/// repotether.toml の [[dev]] の index 番目を、選んだ端末で起動する。
/// command は画面が見せたもの。ファイルを読み直して食い違えば起動しない (見せたものと違うものを動かさない)。
/// 確かめていないコマンドは起動せず、キーを返す (画面が確かめて設定に入れてから、もう一度呼ぶ)
#[tauri::command]
fn dev_start(
    state: State<AppState>,
    path: String,
    index: usize,
    command: String,
    terminal: Option<String>,
) -> Result<DevStart, String> {
    let dir = existing_dir(&path)?;
    let file = core::projectfile::read(&dir);
    let d = file.dev.get(index).ok_or("開発サーバーの書き込みが見つかりません。詳細パネルを開き直してください")?;
    if d.command != command {
        return Err(format!("{} の command が変わりました。詳細パネルを開き直してください", d.file));
    }
    if d.command.is_empty() {
        return Err("command が書いてないので起動できません".into());
    }
    let key = core::projectfile::approval_key(&dir, d.cwd.as_deref(), &d.command);
    if !state.config.lock().unwrap().dev_approved.contains(&key) {
        return Ok(DevStart { started: false, approval_key: Some(key) });
    }
    let cwd = core::projectfile::resolve_cwd(&dir, d.cwd.as_deref())?;
    launch::terminal_line(&cwd, terminal.as_deref().unwrap_or(""), &d.command)?;
    Ok(DevStart { started: true, approval_key: None })
}

/// URL ごとに、手元のポートで何かが待ち受けているか。手元の URL でなければ null
#[tauri::command]
async fn ports_open(urls: Vec<String>) -> Result<Vec<Option<bool>>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        urls.iter()
            .map(|u| core::projectfile::local_port(u).map(core::projectfile::port_open))
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

/// そのフォルダで claude を起動する (選んだ端末で)
#[tauri::command]
fn claude_open(path: String, terminal: Option<String>) -> Result<(), String> {
    let dir = existing_dir(&path)?;
    launch::terminal_run(&dir, terminal.as_deref().unwrap_or(""), "claude", &[])
}

/// そのフォルダで claude を起動し、最初の指示を渡す (新着の「Claude」)。
/// 指示は画面が雛形と通知の URL から作ったもの。端末のシェルを通るので、launch::safe_prompt を通らなければ起動しない
#[tauri::command]
fn claude_with_prompt(path: String, prompt: String, terminal: Option<String>) -> Result<(), String> {
    let dir = existing_dir(&path)?;
    launch::terminal_prompt(&dir, terminal.as_deref().unwrap_or(""), "claude", &prompt)
}

/// セッションを再開する (`claude -r <ID>`)。fork なら元の会話を残して別の会話として続ける (`--fork-session`)。
/// Claude Code はセッションを始めたフォルダごとに記録するので、cwd はそのセッションのフォルダ
#[tauri::command]
fn claude_resume(cwd: String, session_id: String, fork: bool, terminal: Option<String>) -> Result<(), String> {
    if !core::sessions::is_session_id(&session_id) {
        return Err(format!("セッション ID の形ではありません: {session_id}"));
    }
    let dir = existing_dir(&cwd)?;
    let mut args = vec!["-r", session_id.as_str()];
    if fork {
        args.push("--fork-session");
    }
    launch::terminal_run(&dir, terminal.as_deref().unwrap_or(""), "claude", &args)
}

/// セッションの会話の全文
#[tauri::command]
async fn session_transcript(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<core::model::TranscriptEntry>, String> {
    let dir = state
        .config
        .lock()
        .unwrap()
        .claude_projects_dir()
        .ok_or("Claude のログの場所が分かりません")?;
    tauri::async_runtime::spawn_blocking(move || core::sessions::transcript(&dir, &session_id))
        .await
        .map_err(|e| e.to_string())?
}

/// SessionVault の verify で、セッションのログが壊れていないかを検査する (読むだけ)。
/// project_dirs はログのあるフォルダの名前 (Session.project_dir)。空なら何も検査しない
#[tauri::command]
async fn sessionvault_verify(
    state: State<'_, AppState>,
    project_dirs: Vec<String>,
) -> Result<Vec<core::model::SessionFinding>, String> {
    let (exe, dir) = {
        let c = state.config.lock().unwrap();
        (c.sessionvault_path.clone(), c.claude_projects_dir().ok_or("Claude のログの場所が分かりません")?)
    };
    tauri::async_runtime::spawn_blocking(move || {
        let runner = core::sessionvault::resolve(exe.as_deref())?;
        core::sessionvault::verify(&runner, &dir, &project_dirs)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeRetention {
    /// settings.json の場所
    path: String,
    /// 書かれている保存期間。null なら既定
    days: Option<u32>,
    default_days: u32,
}

/// Claude Code のセッションの保存期間 (~/.claude/settings.json の cleanupPeriodDays)
#[tauri::command]
fn get_claude_retention() -> Result<ClaudeRetention, String> {
    let path = core::claude_settings::settings_path().ok_or("Claude Code の設定の場所が分かりません")?;
    Ok(ClaudeRetention {
        days: core::claude_settings::cleanup_days(&path)?,
        path: util::display_path(&path.to_string_lossy()),
        default_days: core::claude_settings::DEFAULT_DAYS,
    })
}

/// 保存期間を書く。null なら項目を消して既定に戻す。ほかの項目は変えない
#[tauri::command]
fn set_claude_retention(days: Option<u32>) -> Result<ClaudeRetention, String> {
    let path = core::claude_settings::settings_path().ok_or("Claude Code の設定の場所が分かりません")?;
    core::claude_settings::set_cleanup_days(&path, days)?;
    get_claude_retention()
}

/// この PC で選べる端末
#[tauri::command]
fn list_terminals() -> Vec<launch::TerminalChoice> {
    launch::terminals()
}

/// GitHub CLI (gh) のログイン状態。ログインしていればアカウント名を返す (トークンは返さない)
#[tauri::command]
async fn check_gh(base_url: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || core::gh::user(&core::gh::host_of(&base_url)))
        .await
        .map_err(|e| e.to_string())?
}

/// OS の資格情報の保管庫 (Windows: 資格情報マネージャー / macOS: キーチェーンアクセス) を開く
#[tauri::command]
fn open_credential_manager() -> Result<(), String> {
    launch::secret_store()
}

/// 新着: 前回取った結果 (キャッシュ)。通信しない
#[tauri::command]
fn inbox_load(state: State<AppState>) -> core::notify::Inbox {
    core::notify::load(&state.inbox_path())
}

/// 新着: GitHub の通知を取り直す。force でなければ、間隔が経っていないアカウントは前回の結果のまま。
/// 取りに行っている最中に呼ばれたら、通信せずに前回の結果を返す
#[tauri::command]
async fn inbox_refresh(state: State<'_, AppState>, force: bool) -> Result<core::notify::Inbox, String> {
    let path = state.inbox_path();
    if state.inbox_refreshing.swap(true, Ordering::SeqCst) {
        return Ok(core::notify::load(&path));
    }
    let cfg = state.config.lock().unwrap().clone();
    let inbox = core::notify::refresh(&cfg, core::notify::load(&path), force).await;
    let saved = core::notify::save(&path, &inbox);
    state.inbox_refreshing.store(false, Ordering::SeqCst);
    saved?;
    Ok(inbox)
}

/// 新着: GitHub の通知のスレッドに書く (op = "read" で既読、"ignore" で購読を外す)。
/// 本人が「済」「黙」を押したときだけ画面が呼ぶ。設定でその書き込みを入れていなければ書かない
#[tauri::command]
async fn inbox_write(state: State<'_, AppState>, account_id: String, thread_id: String, op: String) -> Result<(), String> {
    let cfg = state.config.lock().unwrap().clone();
    let (op, allowed) = match op.as_str() {
        "read" => (core::notify::ThreadOp::MarkRead, cfg.inbox.mark_read_on_done),
        "ignore" => (core::notify::ThreadOp::Ignore, cfg.inbox.ignore_on_mute),
        o => return Err(format!("未対応の操作です: {o}")),
    };
    if !allowed {
        return Err("設定で GitHub への書き込みを入れていません".into());
    }
    let account = core::notify::target_accounts(&cfg)
        .into_iter()
        .find(|a| a.id == account_id)
        .cloned()
        .ok_or_else(|| format!("新着を取るアカウントにありません: {account_id}"))?;
    let token = account.resolve_token()?;
    core::notify::write_thread(&core::config::Account { token, ..account }, &thread_id, op).await
}

/// 新着の手元の状態 (済・後で・黙)。中身の形は画面 (src/lib/inbox.ts の InboxState) が決める。無ければ null
#[tauri::command]
fn inbox_state_get(state: State<AppState>) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(state.cache_dir.join("inbox-state.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// 新着の手元の状態を丸ごと書く。GitHub には何も書かない
#[tauri::command]
fn inbox_state_set(state: State<AppState>, value: serde_json::Value) -> Result<(), String> {
    std::fs::create_dir_all(&state.cache_dir).map_err(|e| e.to_string())?;
    let path = state.cache_dir.join("inbox-state.json");
    // 途中で落ちても前の状態を壊さないよう、別のファイルに書いてから置き換える
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string(&value).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

#[tauri::command]
fn load_snapshot(state: State<AppState>) -> Option<Snapshot> {
    let snap = core::load_snapshot(&state.snapshot_path());
    if let Some(s) = &snap {
        state.remember_repos(s);
    }
    snap
}

/// ローカルを読み直す。include_remote ならリモート一覧も取り直し、そうでなければ前回分を引き継ぐ。
/// scope で git から読み直すリポジトリを絞れる (省略ならすべて)。進み具合は "refresh-progress" イベントで送る。
#[tauri::command]
async fn refresh(
    app: AppHandle,
    include_remote: bool,
    fetch: Option<bool>,
    scope: Option<core::model::Scope>,
) -> Result<Snapshot, String> {
    let state = app.state::<AppState>();
    if !state.pulling.lock().unwrap().is_empty() {
        return Err("pull の最中です。終わってからやり直してください".into());
    }
    if state.refreshing.swap(true, Ordering::SeqCst) {
        return Err("更新中です".into());
    }
    let scope = scope.unwrap_or(core::model::Scope::All);
    let result = refresh_inner(&app, include_remote, fetch.unwrap_or(false), scope).await;
    state.refreshing.store(false, Ordering::SeqCst);
    result
}

async fn refresh_inner(
    app: &AppHandle,
    include_remote: bool,
    fetch: bool,
    scope: core::model::Scope,
) -> Result<Snapshot, String> {
    let state = app.state::<AppState>();
    let cfg = state.config.lock().unwrap().clone();
    let cache_dir = state.cache_dir.clone();
    let snapshot_path = state.snapshot_path();
    let app2 = app.clone();
    let cfg2 = cfg.clone();
    let prev_path = snapshot_path.clone();
    // 前回の結果は、読み直さないリポジトリの引き継ぎと、リモート一覧の引き継ぎの両方に使う。
    // 別スレッドで読んで使い、複製せずにそのまま返してもらう
    let (local, prev) = tauri::async_runtime::spawn_blocking(move || {
        let prev = core::load_snapshot(&prev_path);
        let local = core::build_local(&cfg2, &cache_dir, fetch, &scope, prev.as_ref(), &|m| {
            let _ = app2.emit("refresh-progress", m);
        });
        (local, prev)
    })
    .await
    .map_err(|e| e.to_string())?;

    let snap = if include_remote && cfg.accounts.iter().any(|a| a.enabled) {
        let _ = app.emit("refresh-progress", "リモートの一覧を取得しています".to_string());
        let (repos, errors) = core::fetch_remotes(&cfg).await;
        let mut s = local;
        s.remote_repos = repos;
        s.errors.extend(errors);
        s.remote_fetched_at = Some(chrono::Local::now().to_rfc3339());
        s
    } else {
        core::carry_remote(local, prev.as_ref())
    };
    // GitHub の既定ブランチに、まだ fetch していない新しいコミットがあるか (手元の object を見るだけ)
    let snap = tauri::async_runtime::spawn_blocking(move || {
        let mut s = snap;
        core::mark_remote_new(&mut s);
        s
    })
    .await
    .map_err(|e| e.to_string())?;
    // LockWatch を使う設定なら、手元のリポジトリの一覧を targets.json に書く (中身が変わったときだけ)
    let (snap, err) = {
        let app2 = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let err = write_lockwatch_targets(&app2.state::<AppState>(), &snap).err();
            (snap, err)
        })
        .await
        .map_err(|e| e.to_string())?
    };
    let mut snap = snap;
    if let Some(e) = err {
        snap.errors.push(core::model::SourceError { source: "lockwatch".into(), message: format!("LockWatch: {e}") });
    }
    core::save_snapshot(&snapshot_path, &snap)?;
    state.remember_repos(&snap);
    Ok(snap)
}

/// url を dest にクローンする。dest は存在しないフォルダ。
#[tauri::command]
async fn clone_repo(url: String, dest: String) -> Result<String, String> {
    let dest_path = PathBuf::from(&dest);
    tauri::async_runtime::spawn_blocking(move || core::git::clone(&url, &dest_path))
        .await
        .map_err(|e| e.to_string())??;
    Ok(util::display_path(&dest))
}

/// path のリポジトリで `git pull --ff-only` をする (早送りだけ)。
/// 動かせるのは、画面に渡した取り込み結果にあるリポジトリだけ。読み直しの最中は断る (同じリポジトリを同時に触らないように)
#[tauri::command]
async fn pull_repo(app: AppHandle, path: String) -> Result<core::git::PullResult, String> {
    let state = app.state::<AppState>();
    let key = util::path_key(&path);
    // 先に pull 中の印を付けてから読み直しを見る (読み直しの側は逆の順で見るので、すれ違っても両方が動くことはない)
    if !state.pulling.lock().unwrap().insert(key.clone()) {
        return Err("このリポジトリは pull の最中です".into());
    }
    let result = if state.refreshing.load(Ordering::SeqCst) {
        Err("更新中です。終わってからやり直してください".to_string())
    } else if !state.known_repos.lock().unwrap().contains(&key) {
        Err(format!("{path} は一覧にあるリポジトリではありません"))
    } else {
        tauri::async_runtime::spawn_blocking(move || core::git::pull(Path::new(&path)))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r)
    };
    state.pulling.lock().unwrap().remove(&key);
    result
}

/// target: "vscode" / "terminal" / "explorer"
#[tauri::command]
fn open_in(target: String, path: String, terminal: Option<String>) -> Result<(), String> {
    let p = PathBuf::from(util::display_path(&path));
    // 絶対パスだけ受け付ける (先頭が "-" の値をオプションとして解釈させない)
    if !p.is_absolute() {
        return Err(format!("絶対パスではありません: {path}"));
    }
    if !p.exists() {
        return Err(format!("{} がありません", p.display()));
    }
    match target.as_str() {
        "vscode" => launch::vscode(&p)?,
        "terminal" => launch::terminal(&p, terminal.as_deref().unwrap_or(""))?,
        "explorer" => launch::folder(&p)?,
        t => return Err(format!("未対応の開き方です: {t}")),
    }
    Ok(())
}

/// Web ページのタイトル。関連ページを登録するときの名前の候補にする (title が無ければ空文字)
#[tauri::command]
async fn page_title(url: String) -> Result<String, String> {
    core::pagetitle::fetch(&url).await
}

/// 関連ページのサイトのアイコン (favicon) の中身。無ければ空。一度取ったものはキャッシュのフォルダに残す。
/// 画像の種類は画面の側で中身から見分ける
#[tauri::command]
async fn page_icon(app: AppHandle, url: String, untrusted: Option<bool>) -> tauri::ipc::Response {
    let dir = app.state::<AppState>().cache_dir.join("favicons");
    // repotether.toml に書いてあった URL (人が書いたかもしれない) は、外のサイトの /favicon.ico だけを取る
    let bytes = if untrusted.unwrap_or(false) {
        core::pagetitle::icon_untrusted(&url, &dir).await
    } else {
        core::pagetitle::icon(&url, &dir).await
    };
    tauri::ipc::Response::new(bytes)
}

/// 設定の外部ツール (id で選ぶ) を、フォルダを渡して起動する。
/// 起動するのは設定に保存したプログラムだけ (画面からプログラムの場所は受け取らない)
#[tauri::command]
fn open_external(state: State<AppState>, tool: String, path: String) -> Result<(), String> {
    let dir = existing_dir(&path)?;
    let t = state
        .config
        .lock()
        .unwrap()
        .external_tools
        .iter()
        .find(|t| t.id == tool)
        .cloned()
        .ok_or("設定にない外部ツールです (設定を保存してから使ってください)")?;
    launch::external(&t.command, &t.args, &dir)
}

/// git の所有者チェック (dubious ownership) で読めないリポジトリを、
/// ユーザーのグローバル設定の safe.directory に追加する。
#[tauri::command]
fn trust_repo(path: String) -> Result<(), String> {
    if !Path::new(&path).is_absolute() {
        return Err(format!("絶対パスではありません: {path}"));
    }
    let p = util::display_path(&path).replace('\\', "/");
    let mut cmd = Command::new("git");
    cmd.args(["config", "--global", "--add", "safe.directory", &p]);
    util::hide_window(&mut cmd);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

/// 保存ダイアログを出し、ユーザーが選んだ場所にだけ書く。
/// 画面側から任意のパスに書けないよう、パスは受け取らない。キャンセルなら None。
#[tauri::command]
async fn save_text_with_dialog(
    app: AppHandle,
    default_name: String,
    content: String,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = app
        .dialog()
        .file()
        .set_file_name(&default_name)
        .add_filter("Markdown", &["md"])
        .add_filter("テキスト", &["txt"])
        .blocking_save_file();
    let Some(fp) = picked else { return Ok(None) };
    let path = fp.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, content).map_err(|e| e.to_string())?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let config_path = app.path().app_config_dir()?.join("config.json");
            let cache_dir = app.path().app_cache_dir()?;
            let mut config = Config::load(&config_path);
            // 以前の版の平文トークンを資格情報マネージャーへ移し、設定ファイルから消す
            match config.migrate_plaintext_tokens() {
                Ok(true) => {
                    if let Err(e) = config.save(&config_path) {
                        eprintln!("トークン移行後の保存に失敗しました: {e}");
                    }
                }
                Ok(false) => {}
                Err(e) => eprintln!("トークンを資格情報マネージャーへ移せませんでした: {e}"),
            }
            app.manage(AppState {
                config: Mutex::new(config),
                config_path,
                cache_dir,
                refreshing: AtomicBool::new(false),
                pulling: Mutex::new(Default::default()),
                known_repos: Mutex::new(Default::default()),
                lockwatch_locations: Mutex::new(None),
                toolkeeper_data: Mutex::new(None),
                inbox_refreshing: AtomicBool::new(false),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            load_snapshot,
            inbox_load,
            inbox_refresh,
            inbox_state_get,
            inbox_write,
            inbox_state_set,
            refresh,
            clone_repo,
            pull_repo,
            open_in,
            open_external,
            page_title,
            page_icon,
            trust_repo,
            save_text_with_dialog,
            open_credential_manager,
            read_readme,
            read_project_file,
            suggest_project_file,
            create_project_file,
            dev_start,
            ports_open,
            repo_icon,
            check_gh,
            list_terminals,
            repo_log,
            claude_open,
            claude_with_prompt,
            claude_resume,
            session_transcript,
            sessionvault_verify,
            get_claude_retention,
            set_claude_retention,
            lockwatch_results,
            lockwatch_status,
            lockwatch_open_gui,
            lockwatch_check,
            lockwatch_scan,
            lockwatch_share,
            lockwatch_report_html,
            lockwatch_assess,
            lockwatch_assess_last,
            lockwatch_assess_open_new,
            toolkeeper_results,
            toolkeeper_status,
            toolkeeper_open_gui,
            offstage_status,
            offstage_refresh,
            offstage_open,
            tool_info,
            tool_latest,
            tool_install
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_repos_readme_only_by_name() {
        // src-tauri の親 = RepoTether のリポジトリ直下
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let r = read_readme(root.to_string_lossy().into_owned()).unwrap().expect("README.md があるはず");
        assert_eq!(r.name, "README.md");
        assert!(r.markdown);
        assert!(r.content.starts_with("# RepoTether"));

        // README の無いフォルダは None、相対パスは拒否
        assert!(read_readme(root.join("src-tauri").join("src").to_string_lossy().into_owned())
            .unwrap()
            .is_none());
        assert!(read_readme("relative/path".into()).is_err());
    }
}
