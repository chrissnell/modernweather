/**
 * The traffic table's columns: which exist, which show, and how wide. The choice is kept
 * in the browser, so it survives a reload but is not shared between browsers.
 */

export const COLUMN_IDS = [
  'ts',
  'from',
  'ip',
  'host',
  'kind',
  'client',
  'agent',
  'site',
  'via',
  'method',
  'path',
  'status',
  'result',
  'took'
] as const;

export type ColumnId = (typeof COLUMN_IDS)[number];

/** Width before anyone drags it; an `fr` share takes the room left over. */
export const DEFAULT_WIDTH: Record<ColumnId, string> = {
  ts: '6.5rem',
  from: 'minmax(7rem, 1fr)',
  ip: '9rem',
  host: 'minmax(8rem, 1fr)',
  kind: '6rem',
  client: 'minmax(8rem, 1.6fr)',
  agent: 'minmax(10rem, 2fr)',
  site: 'minmax(7rem, 1fr)',
  via: '8rem',
  method: '4.5rem',
  path: 'minmax(12rem, 2fr)',
  status: '4.5rem',
  result: '6rem',
  took: '4.5rem'
};

export const DEFAULT_SHOWN: ColumnId[] = ['ts', 'from', 'kind', 'client', 'path', 'result', 'took'];

export const MIN_WIDTH = 40;
export const MAX_WIDTH = 1600;

export interface ColumnPrefs {
  /** In table order. */
  shown: ColumnId[];
  /** Pixel widths of columns that were dragged. */
  widths: Partial<Record<ColumnId, number>>;
  /** Let long text run onto more lines instead of being cut. */
  wrap: boolean;
}

export const STORAGE_KEY = 'mw.traffic.columns';

export function defaultPrefs(): ColumnPrefs {
  return { shown: [...DEFAULT_SHOWN], widths: {}, wrap: false };
}

function isColumn(v: unknown): v is ColumnId {
  return typeof v === 'string' && (COLUMN_IDS as readonly string[]).includes(v);
}

export function clampWidth(px: number): number {
  return Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, Math.round(px)));
}

/** Read saved prefs, dropping anything unknown or broken; falls back to the defaults. */
export function parsePrefs(raw: string | null): ColumnPrefs {
  const prefs = defaultPrefs();
  if (!raw) return prefs;
  let v: unknown;
  try {
    v = JSON.parse(raw);
  } catch {
    return prefs;
  }
  if (!v || typeof v !== 'object') return prefs;
  const o = v as Record<string, unknown>;
  if (Array.isArray(o.shown)) {
    const shown = COLUMN_IDS.filter((id) => (o.shown as unknown[]).includes(id));
    if (shown.length > 0) prefs.shown = shown;
  }
  if (o.widths && typeof o.widths === 'object') {
    for (const [id, w] of Object.entries(o.widths)) {
      if (isColumn(id) && typeof w === 'number' && Number.isFinite(w)) prefs.widths[id] = clampWidth(w);
    }
  }
  prefs.wrap = o.wrap === true;
  return prefs;
}

/** Show or hide one column, keeping table order. The last column shown stays. */
export function toggleColumn(shown: readonly ColumnId[], id: ColumnId): ColumnId[] {
  if (shown.includes(id)) return shown.length > 1 ? shown.filter((c) => c !== id) : [...shown];
  return COLUMN_IDS.filter((c) => c === id || shown.includes(c));
}

/**
 * The CSS grid track list: an empty track at each end, so the column gap pads the rows
 * without taking room from the first and last columns. When no column stretches, the end
 * track does, so rows still reach the right edge.
 */
export function gridTemplate(prefs: ColumnPrefs): string {
  const tracks = prefs.shown.map((id) => {
    const w = prefs.widths[id];
    return w != null ? `${w}px` : DEFAULT_WIDTH[id];
  });
  const stretches = tracks.some((t) => t.includes('fr'));
  return ['0px', ...tracks, stretches ? '0px' : 'minmax(0px, 1fr)'].join(' ');
}
