// repotether.toml (リポジトリに書く関連ページと開発サーバー) の、Claude に渡す決まり。
// 概要タブの「ルール」で写し、~/.claude/CLAUDE.md (全プロジェクト共通) に貼ってもらう。

export const PROJECT_FILE_RULE = `## 関連ページと開発サーバーの URL (repotether.toml)

本番・管理画面・開発サーバーの URL は、リポジトリの根の \`repotether.toml\` に書く。RepoTether が読んで、詳細パネルの上にボタンで並べる。

- 書くとき: デプロイ先を決めた・変えたとき、開発サーバーのポートを決めた・変えたとき、管理画面 (Cloudflare・Firebase・Resend など) を使い始めたとき
- コミットしたくない URL (社内の管理画面など) は \`repotether.local.toml\` に書き、\`.gitignore\` か \`.git/info/exclude\` に入れる
- 共有のリポジトリ (ほかの人も触るもの) には \`repotether.toml\` を置かず、\`repotether.local.toml\` だけにする
- 名前は単語 1 つ (本番・管理・開発・Emu など)。URL は http / https だけ。トークンや鍵の入った URL は書かない
- ポートは設定ファイル (vite.config・package.json・firebase.json など) と同じ番号にする
- \`\\\` を含む値 (Windows のパス) は単引用符で書く (\`command = 'scripts\\rb.cmd serve'\`)。二重引用符の中では \`\\r\` などが改行の意味になり、RepoTether はその行を使わない

\`\`\`toml
[[link]]
name = "本番"
url  = "https://example.com"

[[dev]]                    # 開発サーバー。いくつでも書ける
name    = "開発"
command = "pnpm dev"
cwd     = "."              # 省略可。リポジトリの根からの相対
url     = "http://localhost:5173"
\`\`\`
`;
