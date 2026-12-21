//! アプリを起動せずに新着 (GitHub の通知) を取り、件数の内訳を出す。読むだけで、GitHub には何も書かない。
//! 使い方: cargo run --example inbox -- [<キャッシュ.json>] [--force]
//! キャッシュを渡すと、前回の結果を読み、ETag・間隔の待ちもアプリと同じに動く (結果をそこへ書く)。
//! 設定はアプリと同じ %APPDATA%\com.repotether.app\config.json を読む (REPOTETHER_CONFIG で変えられる)。

use std::collections::BTreeMap;
use std::path::PathBuf;

use repotether_lib::core::{config::Config, notify};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let force = args.iter().any(|a| a == "--force");
    let cache = args.iter().find(|a| !a.starts_with("--")).map(PathBuf::from);

    let appdata = PathBuf::from(std::env::var_os("APPDATA").expect("APPDATA"));
    let cfg_path = std::env::var_os("REPOTETHER_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| appdata.join("com.repotether.app").join("config.json"));
    let cfg = Config::load(&cfg_path);

    let prev = cache.as_deref().map(notify::load).unwrap_or_default();
    let t = std::time::Instant::now();
    let inbox = notify::refresh(&cfg, prev, force || cache.is_none()).await;
    eprintln!("{:?}", t.elapsed());

    for a in &inbox.accounts {
        println!(
            "[{}] {} 件  fetched={} poll={:?}s etag={:?}",
            a.label,
            a.items.len(),
            a.fetched_at.as_deref().unwrap_or("-"),
            a.poll_interval,
            a.etag
        );
        if let Some(e) = &a.error {
            println!("  失敗: {e}");
        }
        let mut by: BTreeMap<(String, String), usize> = BTreeMap::new();
        for n in &a.items {
            *by.entry((n.reason.clone(), n.subject_type.clone())).or_default() += 1;
        }
        for ((r, t), c) in by {
            println!("  {c:>4}  {r} {t}");
        }
        for n in a.items.iter().take(5) {
            println!("  - {} {} {}", n.updated_at, n.repo, n.web_url);
        }
    }
    if let Some(p) = cache {
        notify::save(&p, &inbox).expect("キャッシュを書けません");
    }
}
