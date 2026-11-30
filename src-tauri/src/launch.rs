//! フォルダを外部アプリで開く。OS ごとに分ける。
//!
//! | 操作 | Windows | macOS |
//! |---|---|---|
//! | VS Code | Code.exe を直接起動 | `open -a "Visual Studio Code"` |
//! | 端末 | 選んだもの。自動なら Windows Terminal (無ければ PowerShell) | 選んだもの。自動なら Terminal |
//! | フォルダ | エクスプローラー | Finder (`open`) |
//! | 資格情報 | 資格情報マネージャー | キーチェーンアクセス |

use std::path::Path;
use std::process::Command;

#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(not(any(windows, target_os = "macos")))]
pub use other::*;

/// 選べる端末 (この PC で見つかったもの)
#[derive(serde::Serialize)]
pub struct TerminalChoice {
    pub id: &'static str,
    pub label: &'static str,
}

fn spawn(cmd: &mut Command) -> Result<(), String> {
    clean_env(cmd).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// RepoTether 自体を VS Code (の拡張やターミナル) から起動すると、VS Code 内部用の環境変数を引き継ぐ。
/// 特に ELECTRON_RUN_AS_NODE=1 が残っていると Code.exe が Node として動いて窓が開かないので、
/// 外部アプリには渡さない。
///
/// Claude Code の中から起動した場合も、動いているセッションを指す環境変数 (CLAUDECODE など) を渡さない。
/// そのまま渡すと、起動した claude が「Claude Code の中」だと取り違える。利用者が自分で決める設定
/// (CLAUDE_CONFIG_DIR など) は残す。
fn clean_env(cmd: &mut Command) -> &mut Command {
    const CLAUDE_SESSION_VARS: &[&str] = &[
        "CLAUDECODE",
        "CLAUDE_PID",
        "CLAUDE_EFFORT",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDE_CODE_CHILD_SESSION",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_MESSAGING_SOCKET",
        "CLAUDE_CODE_SESSION_ATTENDED",
        "CLAUDE_CODE_ENABLE_TASKS",
        "CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING",
        "CLAUDE_AGENT_SDK_VERSION",
    ];
    for (k, _) in std::env::vars_os() {
        let k = k.to_string_lossy();
        if k.starts_with("ELECTRON_") || k.starts_with("VSCODE_") || CLAUDE_SESSION_VARS.contains(&k.as_ref()) {
            cmd.env_remove(k.as_ref());
        }
    }
    cmd
}

/// 端末に渡してよい引数か (英数字・ハイフンだけ)。シェルを通すので、それ以外は通さない
fn safe_args(args: &[&str]) -> Result<String, String> {
    for a in args {
        if a.is_empty() || !a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(format!("端末に渡せない引数です: {a}"));
        }
    }
    Ok(args.join(" "))
}

/// 設定の外部ツールを、フォルダを渡して起動する。シェルは通さず、引数は 1 つずつそのまま渡す
pub fn external(command: &str, args: &str, dir: &Path) -> Result<(), String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("プログラムの場所が決まっていません".into());
    }
    let args = external_args(args, &dir.to_string_lossy());
    // macOS のアプリ (.app) は実行ファイルではないので open に任せる
    #[cfg(target_os = "macos")]
    let mut cmd = if command.trim_end_matches('/').ends_with(".app") {
        let mut c = Command::new("open");
        c.arg("-a").arg(command).arg("--args");
        c
    } else {
        Command::new(command)
    };
    #[cfg(not(target_os = "macos"))]
    let mut cmd = Command::new(command);
    cmd.args(args).current_dir(dir);
    spawn(&mut cmd).map_err(|e| format!("{command} を起動できません: {e}"))
}

/// 引数の欄を空白で区切り ("..." の中の空白は区切らない)、{path} をフォルダのパスにする。
/// {path} が無ければ最後にフォルダのパスを足す。区切ってから置き換えるので、空白のあるパスも 1 つの引数のまま
fn external_args(template: &str, path: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    let mut started = false;
    for c in template.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(cur);
    }
    if !template.contains("{path}") {
        out.push("{path}".into());
    }
    out.into_iter().map(|a| a.replace("{path}", path)).collect()
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::core::util;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;

    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

    pub fn vscode(dir: &Path) -> Result<(), String> {
        let exe = find_vscode().ok_or("VS Code が見つかりません")?;
        let mut cmd = Command::new(exe);
        cmd.arg(dir);
        util::hide_window(&mut cmd);
        spawn(&mut cmd)
    }

    /// 新しいコンソール窓で開く (PowerShell / cmd / WSL)
    fn console(exe: &str, args: &[&str], dir: &Path) -> Result<(), String> {
        spawn(Command::new(exe).args(args).current_dir(dir).creation_flags(CREATE_NEW_CONSOLE))
    }

    fn on_path(exe: &str) -> bool {
        std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).any(|d| d.join(exe).is_file()))
            .unwrap_or(false)
    }

    fn git_bash() -> Option<PathBuf> {
        let mut cands = vec![];
        for v in ["ProgramFiles", "ProgramW6432"] {
            if let Some(p) = std::env::var_os(v) {
                cands.push(PathBuf::from(p).join("Git").join("git-bash.exe"));
            }
        }
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            cands.push(PathBuf::from(l).join("Programs").join("Git").join("git-bash.exe"));
        }
        cands.into_iter().find(|c| c.is_file())
    }

    pub fn terminals() -> Vec<TerminalChoice> {
        let mut out = vec![];
        if on_path("wt.exe") {
            out.push(TerminalChoice { id: "wt", label: "Windows Terminal" });
        }
        if on_path("pwsh.exe") {
            out.push(TerminalChoice { id: "pwsh", label: "PowerShell 7" });
        }
        out.push(TerminalChoice { id: "powershell", label: "Windows PowerShell" });
        out.push(TerminalChoice { id: "cmd", label: "コマンドプロンプト" });
        if git_bash().is_some() {
            out.push(TerminalChoice { id: "gitbash", label: "Git Bash" });
        }
        if on_path("wsl.exe") {
            out.push(TerminalChoice { id: "wsl", label: "WSL" });
        }
        out
    }

    /// Windows Terminal にこのフォルダを渡してよいか。wt.exe は引数の中の ; をコマンドの区切りとして読むので、
    /// ; のあるパスを渡すと、後ろが別のコマンドとして動く ("C:\Repos\a;calc" なら calc)。
    /// フォルダの名前は人が決められる (展開した zip、Claude のログにあるフォルダ) ので、; があれば渡さず、
    /// ふつうのコンソール窓で開く
    pub(super) fn wt_can_take(dir: &Path) -> bool {
        !dir.to_string_lossy().contains(';')
    }

    /// kind が空なら自動 (Windows Terminal、無ければ PowerShell)
    pub fn terminal(dir: &Path, kind: &str) -> Result<(), String> {
        match kind {
            "" | "wt" if !wt_can_take(dir) => console("powershell.exe", &["-NoExit"], dir),
            "" => {
                if clean_env(Command::new("wt.exe").arg("-d").arg(dir)).spawn().is_ok() {
                    return Ok(());
                }
                console("powershell.exe", &["-NoExit"], dir)
            }
            "wt" => spawn(Command::new("wt.exe").arg("-d").arg(dir)),
            "pwsh" => console("pwsh.exe", &["-NoExit"], dir),
            "powershell" => console("powershell.exe", &["-NoExit"], dir),
            "cmd" => console("cmd.exe", &["/K"], dir),
            "gitbash" => {
                let exe = git_bash().ok_or("Git Bash が見つかりません")?;
                let mut cmd = Command::new(exe);
                cmd.arg(format!("--cd={}", dir.display()));
                spawn(&mut cmd)
            }
            "wsl" => {
                let d = dir.to_string_lossy().into_owned();
                console("wsl.exe", &["--cd", &d], dir)
            }
            k => Err(format!("未対応の端末です: {k}")),
        }
    }

    /// cmd に渡す行。cmd は PATH より先にカレントフォルダを探すので、そのままだと、人のリポジトリに
    /// claude.cmd (.bat / .exe) があればそちらが動く。NoDefaultCurrentDirectoryInExePath を立てている間は
    /// カレントフォルダを探さない。コマンドが終わったら消して、残った窓はふだんどおりに戻す。
    /// 環境変数で渡さず行の中に書くのは、Windows Terminal が動いている窓に引き継ぐと、こちらの環境が届かないから
    pub(super) fn cmd_line(line: &str) -> String {
        const VAR: &str = "NoDefaultCurrentDirectoryInExePath";
        // "=1" と "&&" の間に空白を入れない (入れると値が "1 " になる)
        format!("set {VAR}=1&& {line} & set {VAR}=")
    }

    /// 選んだ端末で dir を開き、その中でコマンドを動かす (終わっても窓は残す)。
    /// program と args は safe_args を通った英数字・ハイフンだけ
    pub fn terminal_run(dir: &Path, kind: &str, program: &str, args: &[&str]) -> Result<(), String> {
        let line = safe_args(&[&[program][..], args].concat())?;
        terminal_line(dir, kind, &line)
    }

    /// 選んだ端末で dir を開き、1 行のコマンドをシェルで動かす (終わっても窓は残す)。
    /// line はシェルにそのまま渡るので、利用者が確かめたもの (開発サーバーの起動の確認を通ったもの) だけを渡す
    pub fn terminal_line(dir: &Path, kind: &str, line: &str) -> Result<(), String> {
        if line.trim().is_empty() || line.contains(['\n', '\r', '\0']) {
            return Err("コマンドは 1 行にしてください".into());
        }
        let for_cmd = cmd_line(line);
        // wt.exe は引数の ; をコマンドの区切りとして読むので、行に ; があれば Windows Terminal に渡さない
        let wt_ok = wt_can_take(dir) && !line.contains(';');
        match kind {
            "" | "wt" if !wt_ok => console("cmd.exe", &["/K", &for_cmd], dir),
            "" | "wt" => {
                let mut wt = Command::new("wt.exe");
                wt.arg("-d").arg(dir).args(["cmd", "/K", &for_cmd]);
                if clean_env(&mut wt).spawn().is_ok() {
                    return Ok(());
                }
                if kind == "wt" {
                    return Err("Windows Terminal を起動できません".into());
                }
                console("cmd.exe", &["/K", &for_cmd], dir)
            }
            "pwsh" => console("pwsh.exe", &["-NoExit", "-Command", line], dir),
            "powershell" => console("powershell.exe", &["-NoExit", "-Command", line], dir),
            "cmd" => console("cmd.exe", &["/K", &for_cmd], dir),
            "gitbash" => {
                let bash = git_bash()
                    .and_then(|g| g.parent().map(|p| p.join("bin").join("bash.exe")))
                    .filter(|b| b.is_file())
                    .ok_or("Git Bash が見つかりません")?;
                let script = format!("{line}; exec bash -i");
                spawn(
                    Command::new(bash)
                        .args(["--login", "-c", &script])
                        .current_dir(dir)
                        // /etc/profile がホームへ移動しないように
                        .env("CHERE_INVOKING", "1")
                        .creation_flags(CREATE_NEW_CONSOLE),
                )
            }
            // WSL の中の claude は Windows 側のセッションを知らないので、コマンドプロンプトで動かす
            "wsl" => console("cmd.exe", &["/K", &for_cmd], dir),
            k => Err(format!("未対応の端末です: {k}")),
        }
    }

    pub fn folder(dir: &Path) -> Result<(), String> {
        spawn(Command::new("explorer.exe").arg(dir))
    }

    pub fn secret_store() -> Result<(), String> {
        spawn(Command::new("control.exe").args(["/name", "Microsoft.CredentialManager"]))
    }

    fn find_vscode() -> Option<PathBuf> {
        // PATH の ...\Microsoft VS Code\bin\code.cmd から Code.exe を引く
        if let Some(path) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path) {
                if dir.join("code.cmd").is_file() {
                    if let Some(exe) = dir.parent().map(|p| p.join("Code.exe")).filter(|e| e.is_file()) {
                        return Some(exe);
                    }
                }
            }
        }
        let mut cands = vec![];
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            cands.push(PathBuf::from(l).join("Programs").join("Microsoft VS Code").join("Code.exe"));
        }
        if let Some(p) = std::env::var_os("ProgramFiles") {
            cands.push(PathBuf::from(p).join("Microsoft VS Code").join("Code.exe"));
        }
        cands.into_iter().find(|c| c.is_file())
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;

    /// `open -a <アプリ> <パス>`。アプリが無ければ open が失敗を返す
    fn open_with(app: &str, dir: &Path) -> Result<(), String> {
        let out = clean_env(Command::new("open").arg("-a").arg(app).arg(dir)).output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!("{app} を開けません: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(())
    }

    pub fn vscode(dir: &Path) -> Result<(), String> {
        open_with("Visual Studio Code", dir)
    }

    pub fn terminals() -> Vec<TerminalChoice> {
        let mut out = vec![TerminalChoice { id: "terminal", label: "ターミナル" }];
        if Path::new("/Applications/iTerm.app").exists() {
            out.push(TerminalChoice { id: "iterm", label: "iTerm" });
        }
        out
    }

    pub fn terminal(dir: &Path, kind: &str) -> Result<(), String> {
        match kind {
            "" | "terminal" => open_with("Terminal", dir),
            "iterm" => open_with("iTerm", dir),
            k => Err(format!("未対応の端末です: {k}")),
        }
    }

    /// ターミナルの新しいウィンドウで dir に移動してコマンドを動かす (iTerm を選んでいてもターミナルで)
    pub fn terminal_run(dir: &Path, kind: &str, program: &str, args: &[&str]) -> Result<(), String> {
        let line = safe_args(&[&[program][..], args].concat())?;
        terminal_line(dir, kind, &line)
    }

    /// line はシェルにそのまま渡るので、利用者が確かめたものだけを渡す
    pub fn terminal_line(dir: &Path, _kind: &str, line: &str) -> Result<(), String> {
        if line.trim().is_empty() || line.contains(['\n', '\r', '\0']) {
            return Err("コマンドは 1 行にしてください".into());
        }
        let out = clean_env(
            Command::new("osascript")
                .args(["-e", "on run argv"])
                .args(["-e", "tell application \"Terminal\" to do script \"cd \" & quoted form of item 1 of argv & \" && \" & item 2 of argv"])
                .args(["-e", "tell application \"Terminal\" to activate"])
                .args(["-e", "end run"])
                .arg(dir)
                .arg(line),
        )
        .output()
        .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!("ターミナルを開けません: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(())
    }

    pub fn folder(dir: &Path) -> Result<(), String> {
        spawn(Command::new("open").arg(dir))
    }

    pub fn secret_store() -> Result<(), String> {
        spawn(Command::new("open").args(["-a", "Keychain Access"]))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod other {
    use super::*;

    pub fn vscode(dir: &Path) -> Result<(), String> {
        spawn(Command::new("code").arg(dir))
    }

    pub fn terminals() -> Vec<TerminalChoice> {
        vec![]
    }

    pub fn terminal(_dir: &Path, _kind: &str) -> Result<(), String> {
        Err("この OS では端末を開けません".into())
    }

    pub fn terminal_run(_dir: &Path, _kind: &str, _program: &str, _args: &[&str]) -> Result<(), String> {
        Err("この OS では端末を開けません".into())
    }

    pub fn terminal_line(_dir: &Path, _kind: &str, _line: &str) -> Result<(), String> {
        Err("この OS では端末を開けません".into())
    }

    pub fn folder(dir: &Path) -> Result<(), String> {
        spawn(Command::new("xdg-open").arg(dir))
    }

    pub fn secret_store() -> Result<(), String> {
        Err("この OS では資格情報の保管庫を開けません".into())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn vscode_internal_env_is_not_passed_on() {
        // VS Code の拡張から起動された状態をまねる
        std::env::set_var("ELECTRON_RUN_AS_NODE", "1");
        std::env::set_var("VSCODE_PID", "123");
        let out = clean_env(Command::new("cmd").args(["/c", "set"])).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(!text.contains("ELECTRON_RUN_AS_NODE"));
        assert!(!text.contains("VSCODE_PID"));
        // ほかの環境変数は残す
        assert!(text.to_uppercase().contains("PATH="));
    }
}

#[cfg(all(test, windows))]
mod terminal_tests {
    use super::*;

    #[test]
    fn detects_terminals_and_rejects_unknown_kind() {
        let ids: Vec<&str> = terminals().iter().map(|t| t.id).collect();
        println!("見つかった端末: {ids:?}");
        // どの Windows にもあるもの
        assert!(ids.contains(&"powershell") && ids.contains(&"cmd"));
        // 決まった種類以外は開かない
        assert!(terminal(std::path::Path::new("C:\\"), "calc").is_err());
    }
}

#[cfg(all(test, windows))]
mod cmd_line_tests {
    use super::*;

    /// ; のあるフォルダは Windows Terminal に渡さない (後ろが別のコマンドとして動くので)
    #[test]
    fn folders_with_a_semicolon_do_not_go_to_windows_terminal() {
        assert!(wt_can_take(Path::new(r"C:\Repos\My App")));
        assert!(wt_can_take(Path::new(r"\\server\share\app")));
        assert!(!wt_can_take(Path::new(r"C:\Repos\a;calc")));
        assert!(!wt_can_take(Path::new(r"C:\Repos\a; calc.exe\sub")));
    }

    /// フォルダの中に同じ名前の .cmd があっても、cmd に渡す行ではそれを動かさないか。
    /// cmd は PATH より先にカレントフォルダを探すので、人のリポジトリに claude.cmd があると、そちらが動く
    #[test]
    fn cmd_does_not_run_a_program_planted_in_the_folder() {
        let dir = std::env::temp_dir().join("repotether-cmd-line-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // PATH には無い名前にする (本物が動かないように)
        let name = "repotether-planted-tool";
        std::fs::write(dir.join(format!("{name}.cmd")), "@echo ran> \"%~dp0marker.txt\"\r\n").unwrap();
        let marker = dir.join("marker.txt");
        let run = |line: &str| {
            Command::new("cmd.exe")
                .args(["/d", "/c", line])
                .current_dir(&dir)
                // Claude Code の中のテストではこの変数が入っているので、ふつうの起動に合わせて外す
                .env_remove("NoDefaultCurrentDirectoryInExePath")
                .output()
                .unwrap()
        };

        // そのまま渡すと動く (動かないなら、下の検査は何も確かめていない)
        run(&format!("{name} -r abc"));
        assert!(marker.is_file(), "フォルダの中の .cmd が動かない環境なので検査にならない");
        std::fs::remove_file(&marker).unwrap();

        run(&cmd_line(&format!("{name} -r abc")));
        assert!(!marker.exists(), "フォルダの中の .cmd が動いた");

        // 終わったあとは元に戻す (窓に残って打つコマンドは、ふだんどおりフォルダの中のものも動く)
        // "set 変数=" のすぐ後ろで区切る (空白をはさむと、消えずに空白が値になる)
        run(&format!("{}& {name}", cmd_line("ver")));
        assert!(marker.is_file(), "コマンドのあとも、フォルダの中を探さないままになっている");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod external_args_tests {
    use super::*;

    #[test]
    fn folder_path_stays_one_argument() {
        let dir = r"C:\My Repos\app";
        // 引数が空ならフォルダのパスだけ
        assert_eq!(external_args("", dir), [dir]);
        // {path} が無ければ最後に足す
        assert_eq!(external_args("--new-window", dir), ["--new-window", dir]);
        // {path} の場所に入る。空白のあるパスでも分かれない
        assert_eq!(external_args("--dir={path} -v", dir), [format!("--dir={dir}"), "-v".to_string()]);
        // "..." の中の空白は区切らない
        assert_eq!(external_args(r#"--title "a b" {path}"#, dir), ["--title", "a b", dir]);
    }
}

#[cfg(test)]
mod safe_args_tests {
    use super::*;

    #[test]
    fn terminal_line_takes_one_line_only() {
        let dir = std::env::temp_dir();
        assert!(terminal_line(&dir, "", "pnpm dev\ncalc").is_err());
        assert!(terminal_line(&dir, "", "pnpm dev\r").is_err());
        assert!(terminal_line(&dir, "", "  ").is_err());
    }

    #[test]
    fn only_plain_tokens_reach_the_shell() {
        assert_eq!(safe_args(&["claude", "-r", "4100683c-53d0", "--fork-session"]).unwrap(), "claude -r 4100683c-53d0 --fork-session");
        assert!(safe_args(&["claude", "&", "calc"]).is_err());
        assert!(safe_args(&["claude", "a;b"]).is_err());
        assert!(safe_args(&["claude", ""]).is_err());
    }
}
