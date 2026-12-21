// 履歴タブの「範囲」: タグ・フォルダ・プロジェクトのどれかで絞る。画面に依存しない純粋な関数
// 値は "" (すべて) / "tag:<タグ>" / "folder:<小文字のパス>" / "project:<key>"

/** 範囲の判定に要るプロジェクトの項目だけ (テストで Project 全体を作らずに済むように) */
export interface ScopeTarget {
  key: string;
  name: string;
  path: string | null;
  tags: string[];
}

export interface ScopeOption {
  value: string;
  label: string;
  /** 範囲に入るプロジェクトの数 */
  count: number;
}

const norm = (p: string) => p.replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();

/** タグは下の階層も含む (「私事」は「私事/ゲーム」も)。フォルダは下のフォルダも含む */
export function inScope(p: ScopeTarget, scope: string): boolean {
  if (!scope) return true;
  if (scope.startsWith("tag:")) {
    const tag = scope.slice(4);
    return p.tags.some((t) => t === tag || t.startsWith(`${tag}/`));
  }
  if (scope.startsWith("folder:")) {
    if (!p.path) return false;
    const dir = scope.slice(7);
    const path = norm(p.path);
    return path === dir || path.startsWith(`${dir}/`);
  }
  if (scope.startsWith("project:")) return p.key === scope.slice(8);
  return true;
}

/** タグの候補。tags は並べたい順 (config の定義順)。どのプロジェクトにも当たらないものは出さない */
export function tagOptions(projects: ScopeTarget[], tags: string[]): ScopeOption[] {
  const out: ScopeOption[] = [];
  for (const t of tags) {
    const value = `tag:${t}`;
    const count = projects.filter((p) => inScope(p, value)).length;
    if (count) out.push({ value, label: t, count });
  }
  return out;
}

/**
 * フォルダの候補。プロジェクトを直に含むフォルダと、プロジェクトのある下のフォルダが 2 つ以上に分かれるフォルダだけ
 * (C:\Repos → mywork のように 1 本道の途中は出さない)。並びはパスの順
 */
export function folderOptions(projects: ScopeTarget[]): ScopeOption[] {
  const direct = new Map<string, string>(); // 小文字のパス -> 表示用のパス
  const kids = new Map<string, Set<string>>();
  for (const p of projects) {
    if (!p.path) continue;
    const segs = p.path.replace(/[\\/]+$/, "").split(/[\\/]/);
    const sep = p.path.includes("\\") ? "\\" : "/";
    for (let i = 1; i < segs.length; i++) {
      const shown = segs.slice(0, i).join(sep) || sep;
      const dir = norm(shown) || "/";
      if (!direct.has(dir)) direct.set(dir, shown);
      const child = norm(segs.slice(0, i + 1).join(sep));
      if (!kids.has(dir)) kids.set(dir, new Set());
      kids.get(dir)!.add(child);
    }
  }
  const projectPaths = new Set(projects.filter((p) => p.path).map((p) => norm(p.path!)));
  const out: ScopeOption[] = [];
  for (const [dir, shown] of direct) {
    const ks = [...(kids.get(dir) ?? [])];
    const holdsProject = ks.some((k) => projectPaths.has(k));
    if (!holdsProject && ks.length < 2) continue;
    const value = `folder:${dir}`;
    out.push({ value, label: shown, count: projects.filter((p) => inScope(p, value)).length });
  }
  return out.sort((a, b) => a.value.localeCompare(b.value));
}

/** 保存してあった範囲が、もう候補に無ければ「すべて」に戻す (タグの名前を変えた・フォルダを消したなど) */
export function validScope(scope: string, options: ScopeOption[]): string {
  return !scope || options.some((o) => o.value === scope) ? scope : "";
}
