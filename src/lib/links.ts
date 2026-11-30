// 関連ページ (プロジェクトごとに登録する、サービスの管理画面などの URL)。

/** 入力を登録できる URL にする (http / https だけ。スキームが無ければ https を補う)。だめなら null */
export function normalizeUrl(raw: string): string | null {
  const s = raw.trim();
  if (!s || /\s/.test(s)) return null;
  const withScheme = /^[a-z][a-z0-9+.-]*:/i.test(s) ? s : `https://${s}`;
  try {
    const u = new URL(withScheme);
    if (u.protocol !== "http:" && u.protocol !== "https:") return null;
    // "localhost" のほかは、ドットの無い名前 (打ちかけの語など) を URL とみなさない
    if (!u.hostname.includes(".") && u.hostname !== "localhost") return null;
    return u.href;
  } catch {
    return null;
  }
}

/** URL のホスト名 (名前が決まらないときの代わり) */
export function hostOf(url: string): string {
  try {
    return new URL(url).hostname;
  } catch {
    return url;
  }
}

/** ログイン画面のタイトルらしいか (管理画面は、ログインせずに取るとこれが返る) */
function looksLikeLogin(title: string): boolean {
  return /\b(sign[\s-]?in|log[\s-]?in|sign[\s-]?up|login|signin)\b|ログイン|サインイン/i.test(title);
}

/** 取ってきたタイトルから、名前の候補を決める。空やログイン画面のものならホスト名にする */
export function titleCandidate(fetched: string, url: string): string {
  const t = fetched.trim();
  return !t || looksLikeLogin(t) ? hostOf(url) : t;
}

/** 詳細パネルの上の行に並べる 1 つ */
export interface BarItem {
  kind: "dev" | "link";
  name: string;
  url: string;
  /** repotether.toml などのファイル名。アプリの設定のものは null */
  file: string | null;
  /** 開発サーバーの起動のコマンド (dev のときだけ) */
  command?: string;
  /** repotether.toml の [[dev]] の何番目か (dev のときだけ。起動に使う) */
  devIndex?: number;
}

/** 同じページかを比べるための形 (末尾の / の有無と、スキーム・ホストの大文字小文字を揃える) */
export function urlKey(url: string): string {
  try {
    const u = new URL(url);
    const path = u.pathname === "/" ? "" : u.pathname.replace(/\/$/, "");
    return `${u.protocol}//${u.host}${path}${u.search}${u.hash}`;
  } catch {
    return url.trim();
  }
}

/**
 * 上の行に並べる順: 開発サーバー (URL のあるもの) → ファイルの関連ページ → アプリの設定の関連ページ。
 * 同じ URL は前にあるものだけを残す
 */
export function barItems(
  file: { links: { name: string; url: string; file: string }[]; dev: { name: string; url: string | null; command: string; file: string }[] } | null,
  appLinks: { title: string; url: string }[],
): BarItem[] {
  const all: BarItem[] = [
    ...(file?.dev ?? [])
      .map((d, i): BarItem | null =>
        d.url ? { kind: "dev", name: d.name, url: d.url, file: d.file, command: d.command, devIndex: i } : null,
      )
      .filter((x): x is BarItem => x != null),
    ...(file?.links ?? []).map((l): BarItem => ({ kind: "link", name: l.name, url: l.url, file: l.file })),
    ...appLinks.map((l): BarItem => ({ kind: "link", name: l.title, url: l.url, file: null })),
  ];
  const seen = new Set<string>();
  return all.filter((x) => {
    const k = urlKey(x.url);
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  });
}
